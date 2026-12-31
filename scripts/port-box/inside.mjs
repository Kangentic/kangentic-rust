// What port-box.mjs runs inside its container, from the checkout in there.
//
//   packages         fetches what Cargo and npm need. The only one that has a network. With `tests-only` it leaves out the browsers and the
//                    program for SSH hosts, which no test with #[ignore] starts. With `played` it fetches only what plays the end to end
//                    files, for a run whose programs come from outside, with `npm` the npm packages alone, and with
//                    `package` all but the browsers and the program for an SSH host. A computer of GitHub runs
//                    these two itself while it loads the image (scripts/port-ci/beside.mjs), and the container then finds them done
//   test [crate]     compiles, and runs the tests that carry no #[ignore]
//   ignored [crate]  runs the tests that carry #[ignore]: they start agents, listen on every address or end processes
//   ignored <1/2>    runs the first of two parts of them. The programs say themselves which tests they have, and that list is cut
//   Both take --devtools: the app with its tools for developers. And --oldest-git or --newest-git.
//   lines [crate]    runs both with counters, for scripts/port-lines.mjs
//   mutants <crate> [files] [--shard=k/n] [--re=<expression>]   breaks the code in one place after the other (cargo-mutants), and
//                    runs both each time
//   specs [groups or files] [switches of port-spec.mjs]   plays end to end files of the original, or with --screens the
//                    files of the screens, on a page that was built outside
//   proof <files> [--devtools]   whether end to end files in Rust can take the place of the old ones (scripts/port-spec/same-tests.mjs)
//   window [parts]    drives the real window. window.mjs has the parts
//   package          builds the deb and the rpm, and compares what is in them with the list
//   bench [steps] [--rounds=3] [--profile]   counts how many busy agents the original and the port carry (scripts/port-bench/ladder.mjs).
//                    With --profile the port alone, and in which functions its page spends the time
//   tools [checks]   asks the port and the original the same and compares: scripts/port-tools-compare.mjs
//
// `ignored` is for this container only. It refuses to run anywhere else.
import { execFileSync, spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { testCount, whyItFailed } from '../port-check-output.mjs';
import { isTestBox } from '../port-spec/box.mjs';
import { BUILT_ELSEWHERE, TARGETS } from '../port-spec/rust-screens.mjs';
import { APP, docTestArguments, examplesToBuild, hasDocTests, PROGRAMS, RUNNING_AGENT, WITH_TOOLS } from '../port-ci/steps.mjs';
import { measure } from '../port-lines.mjs';
import { parseShardArgument, planShards } from '../ui-shard-plan.mjs';
import { openSshServer, trustServer } from './sshd.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..', '..');
const RESULTS = '/box/out/results.txt';
/** Turns on the tools for developers of the app. */
const TOOLS = '--devtools';
/** Goes first on the path, where the port finds its Git. setup.sh made both. */
const GITS = { '--oldest-git': '/opt/git-oldest/bin', '--newest-git': '/opt/git-newest/bin' };
export const gitOf = (words, before = process.env.PATH) => words.filter((word) => word in GITS).map((word) => ({ PATH: `${GITS[word]}:${before}` }))[0] ?? {};
/** The features of one step. Cargo refuses the one of a crate that the step does not build. */
export function featuresOfStep(words, args) {
  const built = WITH_TOOLS.filter((name) => args.includes(name) || args.includes('--workspace'));
  return words.includes(TOOLS) && built.length > 0 ? ['--features', built.map((name) => `${name}/devtools`).join(',')] : [];
}

/** The Cargo arguments of each step, from what `cargo metadata` says of the crates. */
export function testSteps(packages, crate, isWanted) {
  const members = packages.filter((member) => !isWanted || isWanted(member)).map((member) => ({
    name: member.name,
    folder: path.posix.dirname(member.manifest_path.replaceAll('\\', '/').split('/crates/').pop()),
    drawsScreens: member.dependencies.some(({ name }) => name === 'dioxus' || name === 'kangentic-ui-kit'),
    hasDocTests: hasDocTests(member),
    examples: member.targets.filter((target) => target.kind.includes('example') && !target['required-features']).map(({ name }) => name),
  }));
  const chosen = crate ? members.filter(({ name, folder }) => name === crate || name === `kangentic-${crate}` || folder === crate) : members;
  if (chosen.length === 0) throw new Error(crate ? `There is no crate ${crate}` : 'No crate has such a test');
  const selected = crate || isWanted ? chosen.flatMap(({ name }) => ['-p', name]) : ['--workspace'];
  const examples = examplesToBuild(chosen);
  return [
    // First, because `cargo test` stops at the first crate that does not compile.
    { label: 'compile', args: ['build', ...selected, '--tests', '--keep-going'] },
    ...(examples.length > 0 ? [{ label: 'examples a test may start', args: ['build', ...selected, ...examples.flatMap((name) => ['--example', name])] }] : []),
    { label: 'tests', args: ['test', ...selected, '--tests', '--no-fail-fast'] },
    ...(chosen.some((one) => one.hasDocTests) ? [{ label: 'tests in the docs', args: docTestArguments(chosen, selected) }] : []),
  ];
}

/**
 * Tests with #[ignore] that do not run here. They are the other half of a test, and wait for input on their own.
 */
export const LEFT_OUT = ['the_worker_itself', 'gives_back_its_input'];

/** Whether a file of this crate marks a test with #[ignore]. A crate can lie in the folder of another one, and is not looked at for that. */
export function hasIgnored(folder) {
  return fs.readdirSync(folder, { withFileTypes: true }).some((entry) => {
    const inside = path.join(folder, entry.name);
    if (entry.isDirectory()) return !fs.existsSync(path.join(inside, 'Cargo.toml')) && hasIgnored(inside);
    return entry.name.endsWith('.rs') && /^\s*#\[ignore\b/m.test(fs.readFileSync(inside, 'utf8'));
  });
}

/** The app starts the second beside itself, as the hook of an agent, and puts the third on an SSH host. */
const STARTED = [APP, 'kangentic-agent-core', 'kangentic-remote-host-program'];

/** The step that compiles the tests, and the programs with them that they start. In one build, so that all have the same libraries. */
const withPrograms = (step) => (step.label === 'compile'
  ? { ...step, args: [...step.args, ...STARTED.filter((name) => !step.args.includes(name)).flatMap((name) => ['-p', name]), '--bins'] }
  : step);

/**
 * About how long a test with #[ignore] takes, in seconds, for those that take more than ten. The test programs do not say it, so these
 * are from the times in a log of GitHub. A name that is gone or new costs balance and leaves out nothing. They begin in the order of
 * their names, so a long one belongs in a module whose name comes early. One that begins last keeps its part waiting alone.
 */
const LONG_TESTS = {
  'running_agent::designs::a_design_agent_at_rest_ends_while_its_task_is_closed_and_the_next_message_resumes_it': 65,
  'running_agent::workflows::an_agent_whose_turn_hangs_is_interrupted_and_one_with_a_busy_subagent_is_not': 64,
  'running_agent::agents::a_minute_after_the_start_the_trust_of_folders_that_are_gone_is_taken_away': 61,
  'running_agent::agents::an_agent_that_waits_is_paused_unless_its_task_is_open_in_a_window': 61,
  'running_agent::by_itself::the_chosen_agent_names_a_task_checks_a_condition_and_sums_a_finished_task_up': 61,
  'running_agent::workflows::the_agent_of_a_workflow_starts_over_without_its_conversation_and_goes_with_its_workflow': 51,
  'running_agent::a_finished_task_tells_of_its_route_and_of_what_its_agent_did': 46,
  'running_agent::hosts::a_project_on_a_host_has_the_board_of_its_file_and_agents_with_the_users_tools': 46,
  'running_agent::agents::the_monitor_hears_of_an_agent_that_gets_a_prompt_and_its_usage_is_written_while_it_runs': 45,
  'running_agent::typed::the_usage_of_a_project_counts_an_agent_once_while_it_runs_and_after_its_pause': 45,
  'running_agent::open_paths::an_agent_that_finds_no_conversation_starts_a_new_one_once_with_its_first_prompt': 43,
  'running_agent::rest::the_agent_of_a_workflow_goes_on_under_the_account_that_the_owner_picks': 35,
  'running_agent::workflows::a_first_message_too_long_for_the_command_is_typed_once_into_the_agent_of_a_workflow': 32,
  'running_agent::workflows::after_a_restart_a_stopped_agent_is_told_to_go_on_and_one_that_asked_is_not': 32,
  'running_agent::designs::a_note_never_goes_into_the_shell_that_the_tasks_agent_left': 31,
  'running_agent::designs::a_design_agent_that_does_not_start_says_why_and_one_that_asks_gets_the_next_note': 29,
  'running_agent::news::the_window_hears_what_is_announced_for_it_and_nothing_of_a_server_that_fails': 27,
  'running_agent::between_agents::a_conversation_goes_on_under_the_account_that_the_owner_or_its_agent_picks': 25,
  'running_agent::between_agents::a_question_of_search_is_answered_by_the_agent_that_was_chosen': 25,
  'running_agent::typed::a_command_in_the_background_holds_the_turn_until_the_agent_calls_it_a_service': 25,
  'running_agent::hosts::an_older_program_on_a_host_is_replaced_and_its_agent_goes_on_with_its_conversation': 22,
  'running_agent::open_paths::a_command_terminal_goes_on_in_its_slot_under_the_account_that_the_owner_picks': 22,
  'running_agent::typed::a_message_clears_the_owners_draft_a_command_is_typed_and_lines_are_pasted': 22,
  'running_agent::designs::without_a_design_agent_a_note_goes_to_the_tasks_agent_or_waits_for_its_next_start': 21,
  'running_agent::designs::an_edit_pressed_twice_waits_once_and_a_note_to_an_agent_that_starts_comes_after_it': 20,
  'running_agent::typed::a_paste_without_a_sign_gets_a_second_enter_but_not_when_a_dialog_has_opened': 20,
  'running_agent::by_itself::a_workflow_runs_waits_for_a_reopened_task_and_tells_when_it_is_complete': 19,
  'running_agent::by_itself::the_chosen_agent_names_a_command_terminal_after_its_first_prompt': 18,
  'running_agent::hosts::a_host_that_is_removed_ends_its_agents_and_its_address_brings_the_task_back': 17,
  'running_agent::by_itself::a_worktree_is_made_ahead_of_time_and_the_next_task_takes_it': 16,
  'running_agent::designs::the_design_agent_gets_every_message_while_it_starts_works_and_after_a_restart': 15,
  'running_agent::typed::a_card_whose_way_on_is_used_up_stays_stopped_until_the_owner_runs_the_row_again': 15,
  'running_agent::typed::a_row_that_waits_for_the_owners_words_runs_after_the_turn_that_has_them': 15,
  'running_agent::typed::nothing_is_typed_at_a_permission_prompt_or_to_an_agent_that_has_ended': 15,
  'running_agent::by_itself::the_agent_of_a_workflow_opens_pauses_and_goes_on': 14,
  'running_agent::designs::a_note_that_the_design_agent_cannot_take_is_told_and_its_picture_goes_with_it': 14,
  'running_agent::designs::the_design_agent_saves_pages_that_the_owner_and_the_tasks_agent_send_notes_on': 14,
  'running_agent::typed::a_columns_message_waits_for_an_agent_that_starts_and_for_one_that_waits_for_a_place': 14,
  'running_agent::workflows::a_paused_workflow_keeps_its_conversations_over_a_restart_and_goes_on_in_them': 14,
  'running_agent::workflows::a_plan_of_an_agent_is_checked_and_starts_no_more_agents_than_its_column_allows': 14,
  'running_agent::columns::an_agent_starts_from_the_backlog_and_in_a_column_that_begins_to_and_moves_with_its_project': 13,
  'running_agent::hosts::an_agent_on_a_host_goes_on_through_a_cut_and_a_restart_until_its_task_is_done': 13,
  'running_agent::typed::the_turn_in_which_an_agent_left_plan_mode_counts_for_the_column_its_plan_leads_to': 13,
  'running_agent::each_agent::ollama_runs_whole': 12,
  'running_agent::typed::a_yes_that_another_agent_sends_resets_nothing_and_the_owners_does': 12,
  'running_agent::workflows::an_agent_that_pauses_its_own_workflow_ends_its_turn_first': 12,
  'running_agent::tools::a_message_reaches_an_agent_at_work_at_once_or_when_its_turn_ends': 11,
  'running_agent::typed::a_tasks_agent_may_ask_for_a_reset_only_when_its_owner_wrote_to_it': 11,
  'running_agent::typed::an_agent_that_is_still_starting_gets_a_message_once_and_one_called_off_never': 11,
};
/** What any other one takes. */
const USUAL_SECONDS = 3;

const isPart = (word) => /^\d+\/\d+$/.test(word);

/** The tests that the programs name for `--list`. Each program also says how many it has, so no line of it is lost unseen. */
export function listedTests(printed) {
  const names = [...printed.matchAll(/^(\S+): test$/gm)].map((match) => match[1]);
  const said = [...printed.matchAll(/^(\d+) tests?, \d+ benchmarks?$/gm)].reduce((total, match) => total + Number(match[1]), 0);
  if (names.length === 0 || names.length !== said) throw new Error(`The programs say that they have ${said} tests, and ${names.length} of them have a name`);
  return names;
}

/** The names of one part such as `1/2`. A name that two programs have is one entry, because the part is played in all of them. */
export function testsOfPart(listed, part) {
  const { shardIndex, shardTotal } = parseShardArgument(part);
  const weighed = [...new Set(listed)].map((name) => ({ file: name, seconds: LONG_TESTS[name] ?? USUAL_SECONDS }));
  const names = planShards(weighed, shardTotal)[shardIndex - 1].files;
  if (names.length === 0) throw new Error(`Part ${part} has no test, and a run with nothing in it would pass.`);
  return names;
}

/** The step before the tests that asks for their names, and makes of the answer the step that plays one part. */
function cutStep({ label, args }, part) {
  return {
    label: 'which tests there are',
    args: [...args, '--list'],
    next(printed) {
      const listed = listedTests(printed);
      const names = testsOfPart(listed, part);
      return {
        label: `${label}, part ${part}`,
        args: [...args.slice(0, args.indexOf('--')), '--', '--ignored', '--exact', ...names],
        expected: listed.filter((name) => names.includes(name)),
      };
    },
  };
}

/**
 * The names in `expected` that no program played, a name as often as it is missing. It asks for names and not for a number, because a test
 * can start its own program once more, and that one prints its results too.
 */
export function notPlayed(expected, printed) {
  const ended = [...printed.matchAll(/^test (.+?)(?: - should panic)? \.\.\. (?:ok|FAILED)$/gm)].map((match) => match[1]);
  const times = (names, name) => names.filter((other) => other === name).length;
  return [...new Set(expected)].flatMap((name) => Array(Math.max(0, times(expected, name) - times(ended, name))).fill(name));
}

/**
 * The same for the tests with #[ignore]. Without a name it takes the crates that have one, because most have none. A part has the same
 * crates and compiles the same, so Cargo builds nothing anew for it.
 */
export function ignoredSteps(packages, crate, hasOne = ({ manifest_path: manifest }) => hasIgnored(path.dirname(manifest)), part = undefined) {
  const steps = testSteps(packages, crate, crate ? undefined : hasOne);
  const at = steps.findIndex(({ label }) => label === 'tests');
  const args = [...steps[at].args, '--', '--ignored', ...LEFT_OUT.flatMap((name) => ['--skip', name])];
  const all = { label: 'tests with #[ignore]', args };
  const before = args.includes(RUNNING_AGENT) ? steps.slice(0, at).map(withPrograms) : steps.slice(0, at);
  return [...before, part === undefined ? all : cutStep(all, part)];
}

/** All tests, those with #[ignore] too, for the runs that ask what tests see together. */
export const EVERY_TEST = ['--include-ignored', ...LEFT_OUT.flatMap((name) => ['--skip', name])];

/**
 * What cargo-mutants is asked for. In the checkout itself, which is taken anew for each run, so one build is enough. `wishes` are files and
 * the switches of port-box.mjs. A shard takes each n-th break, because the first ones would all be in the first few files. A build has a
 * limit too: a crate can use its own code in its build script, and a break there can keep the build going for ever.
 */
export function mutantArguments(crate, wishes, output) {
  const files = wishes.filter((word) => !word.startsWith('--'));
  const switches = wishes.filter((word) => word.startsWith('--'));
  return ['mutants', '--in-place', '--output', output, '--package', crate.startsWith('kangentic-') ? crate : `kangentic-${crate}`, ...files.flatMap((file) => ['--file', file]),
    ...switches, ...(switches.some((word) => word.startsWith('--shard=')) ? ['--sharding', 'round-robin'] : []),
    '--cargo-arg=--offline', '--build-timeout', '120', '--minimum-test-timeout', '120', '--colors', 'never', '--', '--lib', '--bins', '--tests', '--', ...EVERY_TEST];
}

/**
 * How a run of cargo-mutants ended. It gives 2 for a break nobody noticed, and 3 for one that never ended, which is noticed. With both it
 * gives 3 too. 4: the tests fail without any break.
 */
export const mutantsStatus = (status, missed) => (status === 3 ? (missed > 0 ? 2 : 0) : status ?? 2);

/**
 * For the tests while the code is broken. A break that keeps a loop going can fill a list, so no program gets more than 3 GB of data. And a
 * random test keeps no input that failed once, because it would then notice every later break.
 */
export const FOR_MUTANTS = { CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER: `prlimit --data=${3 * 1024 ** 3}`, PROPTEST_DISABLE_FAILURE_PERSISTENCE: 'true' };

/**
 * Which tests noticed the breaks, the most frequent first, from what the tests printed for each break they caught. One that noticed nearly
 * all of them fails for another reason, and then the run proves nothing.
 */
export function noticedBy(logs, most = 8) {
  const counts = new Map();
  for (const name of logs.flatMap(failedTests)) counts.set(name, (counts.get(name) ?? 0) + 1);
  const unnamed = logs.filter((text) => failedTests(text).length === 0).length;
  return [
    ...[...counts].sort(([, left], [, right]) => right - left).slice(0, most).map(([name, count]) => `${count} of ${logs.length} noticed by ${name}`),
    ...(unnamed > 0 ? [`${unnamed} of ${logs.length} noticed, and no failed test is named: the program ended before it could`] : []),
  ];
}

/** Names of the tests that passed, in the order they ended. */
export function passedTests(text) {
  return [...text.matchAll(/^test (.+?)(?: - should panic)? \.\.\. ok$/gm)].map((match) => match[1]);
}

/** Names of the tests that failed, once each. */
export function failedTests(text) {
  return [...new Set([...text.matchAll(/^test (.+?)(?: - should panic)? \.\.\. FAILED$/gm)].map((match) => match[1]))];
}

/**
 * What the tools for developers answered (`tests/end_to_end/devtools.rs` of the screen tests) and those of an agent with a page: the name of
 * each file, and the file on one line.
 */
function keptAnswers(folder) {
  const files = fs.existsSync(folder) ? fs.readdirSync(folder).filter((name) => /^(devtools-.*|session-page-tools)\.json$/.test(name)).sort() : [];
  return files.flatMap((name) => [`== ${name}`, JSON.stringify(JSON.parse(fs.readFileSync(path.join(folder, name), 'utf8')))]);
}

/** The settings of the image ask for three compilers, for the computer of a person. GitHub has nobody to leave room for. */
const JOBS = process.env.PORT_BOX_JOBS ? { CARGO_BUILD_JOBS: process.env.PORT_BOX_JOBS } : {};

/** Runs a program, shows what it prints and gives it back. `printed` has no errors and warnings between its lines. */
function shown(program, args, environment = {}) {
  return new Promise((resolve) => {
    const child = spawn(program, args, { cwd: ROOT, stdio: ['ignore', 'pipe', 'pipe'], env: { ...process.env, ...JOBS, ...environment } });
    let text = '';
    let printed = '';
    for (const [stream, out] of [[child.stdout, process.stdout], [child.stderr, process.stderr]]) {
      stream.setEncoding('utf8');
      stream.on('data', (piece) => { text += piece; out.write(piece); });
    }
    child.stdout.on('data', (piece) => { printed += piece; });
    child.on('error', (error) => resolve({ status: null, text: `${text}${error.message}\n`, printed }));
    child.on('close', (status) => resolve({ status, text, printed }));
  });
}

/** The cases in the lines `port-spec.mjs` writes. */
function casesIn(text) {
  return [...text.matchAll(/^(passed|failed|needs the VM|left out|skipped by the test)(?: \[[^\]]*\])? {2}(\S+\.(?:spec\.ts|rs)): /gm)]
    .map(([, status, spec]) => ({ status, spec }));
}

/** 0 only when every file has a case and none failed. `port-spec.mjs` itself forgives a file that did not load. */
export function specsStatus(status, text, files) {
  const played = new Set(casesIn(text).map(({ spec }) => spec));
  if (status === 0 && !files.every((spec) => played.has(spec))) return 1;
  return status ?? 2;
}

/** How the cases of each group ended. `files` are the ones that were played. */
export function groupNumbers(text, groups, files) {
  const cases = casesIn(text);
  const count = (specs) => {
    const those = cases.filter(({ spec }) => specs.includes(spec));
    const ended = [...new Set(those.map(({ status }) => status))].sort()
      .map((status) => `${those.filter((one) => one.status === status).length} ${status}`);
    const unplayed = specs.filter((spec) => !those.some((one) => one.spec === spec));
    return `${specs.length} files, ${those.length} cases: ${ended.join(', ') || 'none'}${unplayed.length > 0 ? `. NOT PLAYED: ${unplayed.join(' ')}` : ''}`;
  };
  const lines = [...groups].map(([name, specs]) => [name, specs.filter((spec) => files.includes(spec))])
    .filter(([, specs]) => specs.length > 0)
    .map(([name, specs]) => `${name}: ${count(specs)}`);
  return [...lines, `all: ${count(files)}`];
}

/** The last lines of each start in `logs.txt`, and as much of it as somebody can read. With many starts each gets less. */
export function lastOfEach(text, { ofOne = 120, most = 1500 } = {}) {
  const starts = text.split(/^(?=== )/m).filter(Boolean).map((start) => start.trimEnd().split('\n'));
  // Two lines of each are its name and how much was left out.
  const kept = Math.min(ofOne, Math.max(1, Math.floor(most / starts.length) - 2));
  return starts.flatMap(([head, ...lines]) => [
    head, ...(lines.length > kept ? [`(${lines.length - kept} lines before)`] : []), ...lines.slice(-kept),
  ]).map((line) => line.slice(0, 1000));
}

/** What Playwright said of each case that failed, from `cases.jsonl`: a click names there what was in its way. */
export function whatFailed(text) {
  return text.split('\n').filter(Boolean).map((line) => JSON.parse(line)).flatMap(({ spec, cases }) => cases
    .filter(({ status, errors }) => !['passed', 'skipped'].includes(status) && errors.length > 0)
    .flatMap(({ name, errors }) => [`== ${spec}: ${name}`, ...errors.flatMap((error) => error.split('\n'))]));
}

/** What stopped or hurt the page in each case, also in one that passed: the next case starts on what is left of it. */
export function whatBroke(text) {
  return text.split('\n').filter(Boolean).map((line) => JSON.parse(line)).flatMap(({ spec, cases }) => cases
    .map(({ name, console = [], pageErrors = [] }) => ({ name, said: [...console.filter((line) => line.includes('panicked at')), ...pageErrors] }))
    .filter(({ said }) => said.length > 0)
    .flatMap(({ name, said }) => [`== ${spec}: ${name}`, ...said.flatMap((one) => one.split('\n').slice(0, 12))]));
}

function write(lines) {
  fs.appendFileSync(RESULTS, `${lines.join('\n')}\n`);
}

const why = (label, text) => whyItFailed([{ label, text }], { most: 400, log: 'what the script printed' });

/** Runs the work only when `file` is not what it was the last time it worked. */
async function whenChanged(name, file, work) {
  const mark = path.join('/box/work', `${name}.sha256`);
  const now = createHash('sha256').update(fs.readFileSync(path.join(ROOT, file))).digest('hex');
  if (fs.existsSync(mark) && fs.readFileSync(mark, 'utf8') === now) return true;
  fs.rmSync(mark, { force: true });
  if (!await work()) return false;
  fs.writeFileSync(mark, now);
  return true;
}

async function packages(extra) {
  const works = async (program, ...args) => (await shown(program, args)).status === 0;
  const npm = () => whenChanged('node-modules', 'package-lock.json', () => works('npm', 'ci', '--no-audit', '--no-fund'));
  if (extra === 'npm') return await npm() ? 0 : 1;
  if (extra === 'played') return await npm() && await works('npx', 'playwright', 'install', 'chromium') ? 0 : 1;
  // Its lock file is made again on every fetch, so nothing is saved by asking first.
  if (!await works('cargo', 'fetch', '--locked')) return 1;
  if (!await npm()) return 1;
  if (extra === 'tests-only') return 0;
  // It passes over a browser that is there, so a new name in this list needs no new lock file.
  // None of what follows is in a package, and the program for a host is there for one processor only.
  if (extra === 'package') return 0;
  if (!await works('npx', 'playwright', 'install', 'chromium', 'webkit')) return 1;
  // What the app puts on an SSH host. It comes from src/, which never changes, and from Node's own server.
  const hasHostProgram = await whenChanged('host-program', path.join('scripts', 'build-host.mjs'), () => (
    works(process.execPath, path.join('scripts', 'build-host.mjs'), '--arch', 'x64')
  ));
  return hasHostProgram ? 0 : 1;
}

/**
 * The program people install is compiled as one piece, and the 8 GB of the container are not enough for that. In here it
 * comes in parts. It does the same, and starts a little later.
 */
export const IN_PARTS = { CARGO_PROFILE_SHIP_LTO: 'thin', CARGO_PROFILE_SHIP_CODEGEN_UNITS: '16' };

/** Where the packages lie for every part that takes them. They are compiled in a folder of their own (setup-package.sh). */
const PACKAGES = path.join(ROOT, 'target', 'ship', 'bundle');

async function packageFiles() {
  // Those of an earlier commit would be delivered when this run makes none.
  fs.rmSync(path.join(ROOT, 'target', 'ship'), { recursive: true, force: true });
  takeScreens();
  if (!await unpackChromium()) return 1;
  // They are made where the page is, and the package keeps them for whoever reads a report.
  const number = fs.readFileSync('/box/in/screens/page-number.txt', 'utf8').trim();
  const names = path.join(process.env.CARGO_TARGET_DIR, 'page-names');
  fs.mkdirSync(names, { recursive: true });
  fs.copyFileSync('/box/in/page-names.wasm', path.join(names, `${number}.wasm`));
  const { status, text } = await shown('cargo', ['run', '--offline', '--locked', '-p', 'kangentic-app', '--', 'package', '--built-screens'], {
    ...CHROMIUM, ...IN_PARTS, CARGO_NET_OFFLINE: 'true',
  });
  const out = '/box/out/packages';
  const built = path.join(process.env.CARGO_TARGET_DIR, 'ship', 'bundle');
  if (status === 0) fs.cpSync(built, PACKAGES, { recursive: true });
  const made = ['deb', 'rpm'].flatMap((kind) => {
    const folder = path.join(PACKAGES, kind);
    return fs.existsSync(folder) ? fs.readdirSync(folder).filter((name) => name.endsWith(`.${kind}`)).map((name) => path.join(folder, name)) : [];
  });
  fs.mkdirSync(out, { recursive: true });
  for (const file of made) fs.copyFileSync(file, path.join(out, path.basename(file)));
  const isWhole = status === 0 && made.length === 2;
  // For the window mode, which walks through the deb and has to know that it is of its own commit.
  if (isWhole) {
    const { PACKAGED_COMMIT } = await import('./window.mjs');
    fs.writeFileSync(path.join(ROOT, PACKAGED_COMMIT), execFileSync('git', ['rev-parse', 'HEAD'], { cwd: ROOT, encoding: 'utf8' }).trim());
  }
  write([
    ...(isWhole ? [] : why('package', text)),
    ...made.map((file) => `${path.basename(file)}: ${fs.statSync(file).size} bytes`), `Packages: ${isWhole ? 'passed' : 'failed'}`,
  ]);
  return isWhole ? 0 : status || 1;
}

const test = (...words) => play('Linux tests', testSteps, words);

/** Runs the work beside the SSH server that the tests with #[ignore] need. */
async function withEveryTest(what, work) {
  if (!isTestBox()) throw new Error(`The tests with #[ignore] run in the test container only: node scripts/port-box.mjs ${what}`);
  const server = await openSshServer({ folder: '/box/out/sshd' });
  trustServer(server);
  try {
    return await work({ PORT_TEST_SSH_HOST: server.address });
  } finally {
    await server.cut();
  }
}

function ignored(...words) {
  const part = words.find(isPart);
  const stepsOf = (members, crate) => ignoredSteps(members, crate, undefined, part);
  return withEveryTest('ignored', (environment) => play('Linux tests with #[ignore]', stepsOf, words.filter((word) => word !== part), { namesPassed: true, environment }));
}

const lines = (...crates) => withEveryTest('lines', async (environment) => {
  const { passed, said, file } = await measure({ crates, name: 'linux', forTests: EVERY_TEST, environment, offline: true });
  fs.copyFileSync(file, '/box/out/lines.json');
  write([
    ...(passed ? [] : [...failedTests(said).map((name) => `failed  ${name}`), ...why('tests with counters', said)]),
    `Lines: measured, and the tests ${passed ? 'passed' : 'FAILED'}`,
  ]);
  return passed ? 0 : 1;
});

/** What the tests printed for each break they caught. */
function logsOfCaught(folder) {
  const { outcomes } = JSON.parse(fs.readFileSync(path.join(folder, 'outcomes.json'), 'utf8'));
  return outcomes.filter(({ summary }) => summary === 'CaughtMutant').map((one) => fs.readFileSync(path.join(folder, one.log_path), 'utf8'));
}

const mutants = (crate, ...wishes) => withEveryTest('mutants', async (environment) => {
  const output = path.join(ROOT, 'dist', 'port-mutants');
  fs.rmSync(output, { recursive: true, force: true });
  fs.mkdirSync(output, { recursive: true });
  const { status } = await shown('cargo', mutantArguments(crate, wishes, output), { ...environment, ...FOR_MUTANTS });
  const found = (name) => fs.readFileSync(path.join(output, 'mutants.out', `${name}.txt`), 'utf8').split('\n').filter(Boolean);
  const [missed, timeout, caught, unviable] = ['missed', 'timeout', 'caught', 'unviable'].map(found);
  write([`Breaks: ${caught.length} noticed, ${missed.length} not noticed, ${timeout.length} never ended, ${unviable.length} do not compile`,
    ...missed.map((name) => `not noticed  ${name}`), ...timeout.map((name) => `never ended  ${name}`),
    ...noticedBy(logsOfCaught(path.join(output, 'mutants.out')))]);
  return mutantsStatus(status, missed.length);
});

async function play(title, stepsOf, words, { namesPassed = false, environment } = {}) {
  const [crate] = words.filter((word) => !word.startsWith('--'));
  const metadata = execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1', '--offline'], { cwd: ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  const failures = [];
  const steps = stepsOf(JSON.parse(metadata).packages, crate);
  while (steps.length > 0) {
    const { label, args, next, expected = [] } = steps.shift();
    const started = Date.now();
    const ended = await shown('cargo', [args[0], '--offline', '--locked', ...featuresOfStep(words, args), ...args.slice(1)], { ...environment, ...gitOf(words) });
    let { status, text } = ended;
    if (status === 0) {
      try {
        if (next) steps.unshift(next(ended.printed));
        const missing = notPlayed(expected, ended.printed);
        if (missing.length > 0) throw new Error(`These tests of this part did not run: ${missing.join(', ')}`);
      } catch (error) {
        [status, text] = [1, `${text}\n${error.message}\n`];
      }
    }
    const line = `== ${label}: ${status === 0 ? 'passed' : 'FAILED'} in ${Math.round((Date.now() - started) / 1000)} s${testCount(text)}`;
    console.log(line);
    write([line, ...(namesPassed ? passedTests(text).map((name) => `passed  ${name}`) : []), ...failedTests(text).map((name) => `failed  ${name}`)]);
    if (status !== 0) failures.push({ label, text });
    // Every step after it would stop at the same errors.
    if (status !== 0 && label === 'compile') break;
  }
  write(failures.flatMap(({ label, text }) => why(label, text)));
  const verdict = `${title}: ${failures.length > 0 ? 'failed' : 'passed'}`;
  write(['', verdict]);
  console.log(verdict);
  return failures.length > 0 ? 1 : 0;
}

/** The pages that were built outside: the port's where a build takes it from, the viewer's beside the program. */
function takeScreens() {
  const screens = path.join(ROOT, 'crates', 'app', 'screens');
  fs.rmSync(screens, { recursive: true, force: true });
  fs.cpSync('/box/in/screens', screens, { recursive: true });
  for (const profile of ['debug', 'release']) {
    const viewer = path.join(process.env.CARGO_TARGET_DIR ?? path.join(ROOT, 'target'), profile, 'artifact-viewer');
    fs.rmSync(viewer, { recursive: true, force: true });
    fs.cpSync('/box/in/viewer', viewer, { recursive: true });
  }
}

/** The programs of the port that a window needs in here, and the folder they are in. */
const PORT_PROGRAMS = PROGRAMS.slice(0, 3).flatMap((name) => ['-p', name]);

async function bench(...words) {
  const profiles = words.includes('--profile');
  const steps = words.find((word) => !word.startsWith('--'));
  const rounds = words.find((word) => word.startsWith('--rounds='));
  if (!isTestBox()) throw new Error('This starts agents, so it runs in the test container only: node scripts/port-box.mjs bench');
  takeScreens();
  const isBuilt = (await shown('cargo', ['build', '--release', '--offline', '--locked', ...PORT_PROGRAMS])).status === 0
    && (await shown(process.execPath, [path.join('scripts', 'build.js')])).status === 0;
  if (!isBuilt) {
    write(['The programs did not compile.']);
    return 2;
  }
  const { target_directory: target } = JSON.parse(execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1', '--offline'], { cwd: ROOT, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }));
  const output = path.join(ROOT, 'dist', 'port-ladder');
  fs.rmSync(output, { recursive: true, force: true });
  const { status, text } = await shown('xvfb-run', [
    '-a', '-s', '-screen 0 1920x1200x24', process.execPath, path.join('scripts', 'port-bench', 'ladder.mjs'),
    ...(profiles ? ['--profile'] : ['--program', 'electron-build']), '--program', `port:${path.join(target, 'release', 'kangentic-app')}`,
    '--out', output, ...(steps ? ['--steps', steps] : []), ...(rounds ? [rounds] : []),
  ]);
  write([text]);
  const logs = path.join(output, 'programs.log');
  if (status !== 0 && fs.existsSync(logs)) write(['What the programs printed:', ...lastOfEach(fs.readFileSync(logs, 'utf8'))]);
  return status ?? 2;
}

/** The programs that another computer built. It gives false when there are none. What came through GitHub has lost the right to run. */
export function takePrograms(from = '/box/in/programs', target = path.join(ROOT, 'target', 'debug')) {
  if (!fs.existsSync(from)) return false;
  fs.mkdirSync(target, { recursive: true });
  for (const name of fs.readdirSync(from)) {
    fs.copyFileSync(path.join(from, name), path.join(target, name));
    fs.chmodSync(path.join(target, name), 0o755);
  }
  return true;
}

/** The port as the end to end files start it. */
async function portForSpecs(words) {
  if (!takePrograms()) return buildPort(words);
  takeScreens();
  // Its own files in Rust play the end to end tests, and they came too.
  process.env[BUILT_ELSEWHERE[TARGETS.e2e]] = path.join(ROOT, 'target', 'debug', TARGETS.e2e);
  console.log('== the programs of the port came from outside, so nothing is compiled');
  return true;
}

/** What Cargo is asked for the programs of the port. `words` are those of port-box.mjs. */
export function programArguments(words, extra = []) {
  const programs = PROGRAMS.flatMap((name) => ['-p', name]);
  return ['build', '--offline', '--locked', ...featuresOfStep(words, programs), ...programs, ...extra];
}

/** The port with the page that was built outside. */
async function buildPort(words, extra = []) {
  takeScreens();
  const { status } = await shown('cargo', programArguments(words, extra));
  if (status !== 0) write(['The port did not compile.']);
  return status === 0;
}

/** Chromium's files in the volume. */
const CHROMIUM = { CEF_PATH: '/box/work/chromium' };

/** Unpacks the archive that port-box.mjs handed in, unless its files are there already. */
async function unpackChromium() {
  const { status } = await shown(process.execPath, [path.join('scripts', 'port-chromium.mjs'), 'get', '--from', '/box/in'], CHROMIUM);
  if (status !== 0) write(['Chromium could not be unpacked.']);
  return status === 0;
}

/** What a part of the window mode needs beside its script. */
async function buildForWindow(part) {
  // It takes the package that is there.
  if (part === 'installed') return true;
  if (part === 'secrets') {
    const example = await shown('cargo', ['build', '--offline', '--locked', '-p', 'kangentic-boards-shared', '--example', 'secret_round_trip']);
    if (example.status !== 0) write(['The example that saves a secret did not compile.']);
    return example.status === 0;
  }
  const { OPTIMIZED_PARTS } = await import('./window.mjs');
  const profile = OPTIMIZED_PARTS.includes(part) ? ['--release'] : [];
  if (!await unpackChromium() || !await buildPort([], profile)) return false;
  const helper = await shown('cargo', ['build', '--offline', '--locked', '-p', 'kangentic-chromium-pane', '--features', 'engine', '--bin', 'kangentic-chromium', ...profile], CHROMIUM);
  if (helper.status !== 0) write(['The program with Chromium did not compile.']);
  return helper.status === 0;
}

/** One after the other in one turn of the container, so the program is built once for all of them. */
async function windowParts(...words) {
  const switches = words.filter((word) => word.startsWith('--'));
  const parts = words.filter((word) => !word.startsWith('--'));
  let worst = 0;
  for (const part of parts.length > 0 ? parts : ['drive']) worst = Math.max(worst, await windowPart(part, switches));
  return worst;
}

async function windowPart(part, switches = []) {
  if (!await buildForWindow(part)) return 2;
  const { status, text } = await shown('xvfb-run', [
    '-a', '-s', '-screen 0 1920x1200x24', 'dbus-run-session', '--', process.execPath, path.join('scripts', 'port-box', 'window.mjs'), part, ...switches,
  ]);
  write([`== window ${part}: ${status === 0 ? 'passed' : 'FAILED'}`, text]);
  return status ?? 2;
}

async function tools(...words) {
  if (!await buildPort(words)) return 2;
  const output = path.join(ROOT, 'dist', 'port-tools');
  fs.rmSync(output, { recursive: true, force: true });
  const { status } = await shown('xvfb-run', ['-a', process.execPath, path.join('scripts', 'port-tools-compare.mjs'), ...words], { CI: '1' });
  const report = path.join(output, 'results.txt');
  write([fs.existsSync(report) ? fs.readFileSync(report, 'utf8') : 'port-tools-compare.mjs gave no results.']);
  return status ?? 2;
}

/** Whether end to end files in Rust can take the place of the old ones. */
async function proof(...words) {
  if (!await portForSpecs(words)) return 2;
  const { status, text } = await shown('xvfb-run', [
    '-a', process.execPath, path.join('scripts', 'port-spec', 'same-tests.mjs'), ...words, '--write', '/box/out/proof.json',
  ], { CI: '1' });
  write([text]);
  return status ?? 2;
}

async function specs(...words) {
  const { allSpecs, isRustOnly, readGroups, specsNamed } = await import('../port-spec/files.mjs');
  const { resultsFolder } = await import('../port-spec.mjs');
  const { isRust } = await import('../port-spec/rust-screens.mjs');
  const isOriginal = words.includes('--original');
  const isWebKit = words.includes('--webkit');
  const hasScreens = words.includes('--screens');
  const tier = hasScreens ? 'ui' : 'e2e';
  const switches = words.filter((word) => word.startsWith('--') && word !== '--screens');
  const named = words.filter((word) => !word.startsWith('--'));
  const known = { specs: allSpecs(ROOT), groups: readGroups(ROOT) };
  const files = [...new Set((named.length > 0 ? named : [tier]).flatMap((word) => specsNamed(word, known)))]
    .filter((spec) => spec.startsWith(`${tier}/`) && !(isOriginal && isRustOnly(spec)) && !(isWebKit && isRust(spec)));
  if (files.length === 0) throw new Error(`That names no file of ${tier} to play`);
  if (!isOriginal && !hasScreens && !await portForSpecs(words)) return 2;
  const output = path.join(ROOT, 'dist', 'port-spec', resultsFolder({ original: isOriginal, webkit: isWebKit }));
  // The volume keeps what an earlier commit gave, and these results are said to be of this one.
  fs.rmSync(output, { recursive: true, force: true });
  const { status } = await shown('xvfb-run', [
    '-a', process.execPath, path.join('scripts', 'port-spec.mjs'), ...files, ...switches,
  ], { CI: '1', ...(hasScreens ? { PORT_SPEC_PAGE: '/box/in/spec-page' } : {}) });
  const report = path.join(output, 'cases.txt');
  const text = fs.existsSync(report) ? fs.readFileSync(report, 'utf8') : '';
  const numbers = groupNumbers(text, known.groups, files);
  write([...numbers, '', text]);
  const said = path.join(output, 'cases.jsonl');
  const told = fs.existsSync(said) ? fs.readFileSync(said, 'utf8') : '';
  const broke = whatBroke(told);
  if (broke.length > 0) write(['What broke in the page:', ...broke, '']);
  if (status !== 0 && told) write(['What Playwright said:', ...whatFailed(told), '']);
  const logs = path.join(output, 'logs.txt');
  if (status !== 0 && fs.existsSync(logs)) write(['What the port logged:', ...lastOfEach(fs.readFileSync(logs, 'utf8'))]);
  const answers = keptAnswers(output);
  if (answers.length > 0) write(answers);
  console.log(numbers.join('\n'));
  return specsStatus(status, text, files);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const [what, ...rest] = process.argv.slice(2);
  const work = { packages, test, ignored, lines, mutants, specs, proof, bench, tools, window: windowParts, package: packageFiles }[what];
  if (!work) throw new Error(`inside.mjs has no ${what}`);
  process.exitCode = await work(...rest);
}
