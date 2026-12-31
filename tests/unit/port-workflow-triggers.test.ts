import { describe, it, expect } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { WORKFLOWS_DIR, readWorkflow } from './helpers/read-workflow';
import { RELEASE_WORKFLOW } from './helpers/release-workflow';

// Three workflows in this repo start by themselves, the check of the Rust app, the caches it reads and the long tests of the night, and none that publishes, signs or writes runs here at
// all. The one exception to the second is a scan that writes its results to this repo's own page.
//
// The workflows came with the desktop repo. There they run on pushes, pull requests, comments and a
// schedule, and two of them publish packages. Here a push has to start the first two alone, also
// once GitHub Actions is on.
//
// The `port-` in this file's name matters: scripts/port-check.mjs runs these tests for a branch that
// changed nothing but `.github/`.
//
// The YAML is read line by line, as in ci-workflow-hygiene.test.ts, because no YAML parser is a direct
// dependency. A shape the reader does not know is an error, so it cannot pass unread.
//
// Tier: Unit.

/** `workflow_call` starts nothing by itself: another workflow has to call the file. */
const NEVER_BY_ITSELF = ['workflow_dispatch', 'workflow_call'];

/**
 * Workflows that may start by themselves, each with its triggers and why. The owner decides that, once
 * Actions is on. Empty until then.
 */
const MAY_START_BY_ITSELF: Record<string, { triggers: string[]; reason: string }> = {
  'rust-ci.yml': {
    triggers: ['pull_request', 'push', 'schedule'],
    reason: 'The check that a merge needs. It reads and never writes, and has no secret. '
      + 'Each night it plays everything on main, because a pull request plays only what it can break.',
  },
  'rust-cache.yml': {
    triggers: ['push'],
    reason: 'Fills the caches of main that the check reads. It was a part of that check, and has no secret either.',
  },
  'rust-nightly.yml': {
    triggers: ['schedule'],
    reason: 'What is too long for a pull request, on main by night. It reads and never writes, and has no secret.',
  },
};

/**
 * What makes a workflow publish, sign or write somewhere. The token of the run itself is no such secret, and
 * `security-events` only puts the results of a scan on this repo's own page.
 */
const REACHES_OUTSIDE = [
  /\b(npm|pnpm|yarn|cargo)\b.*(?<!-)\bpublish\b/,
  /--publish[ =](?!never\b)/,
  /\bgit push\b/,
  /\bgh release (create|upload|edit|delete)\b/,
  /(?<!\bsecurity-events)\s*: *["']?write(-all)?["']?\s*([,}]|$)/m,
  /\bsecrets\b(?!\.GITHUB_TOKEN\b)/,
];

const GUARD = "github.repository == 'Kangentic/kangentic'";

/**
 * The one job that runs in any repo, because it is the one that says no. It is let through only as long as it takes nothing: no action,
 * no secret and no right. `port-release.test.ts` plays it.
 */
const SAYS_NO = { workflow: RELEASE_WORKFLOW, job: 'right-repo' };

function onlySaysNo(name: string, job: Job): boolean {
  return name === SAYS_NO.workflow && job.id === SAYS_NO.job
    && /^ {4}permissions: \{\}$/m.test(job.body) && !/\buses:|\bsecrets\b|\$\{\{/.test(job.body) && !REACHES_OUTSIDE.some((pattern) => pattern.test(job.body));
}

function workflowNames(): string[] {
  return fs.readdirSync(WORKFLOWS_DIR).filter((name) => /\.ya?ml$/.test(name)).sort();
}

function withoutComments(source: string): string[] {
  return source.split('\n').filter((line) => !/^\s*(#.*)?$/.test(line)).map((line) => line.replace(/\s+#.*$/, ''));
}

/** The names of all events that start a workflow. */
function triggersOf(name: string, source: string): string[] {
  const lines = withoutComments(source);
  const starts = lines.flatMap((line, index) => (/^(on|'on'|"on")\s*:/.test(line) ? [index] : []));
  if (starts.length !== 1) throw new Error(`${name} has ${starts.length} top-level on: keys, not one.`);
  const value = lines[starts[0]].replace(/^[^:]+:\s*/, '').trim();
  const unquoted = (text: string): string => text.trim().replace(/^(['"])(.*)\1$/, '$2');
  const checked = (events: string[]): string[] => {
    const odd = events.find((event) => !/^[a-z_]+$/.test(event));
    if (events.length === 0 || odd !== undefined) throw new Error(`${name} writes on: in a shape this test cannot read (${odd ?? 'no event'}).`);
    return events;
  };
  if (value !== '') return checked(value.startsWith('[') && value.endsWith(']') ? value.slice(1, -1).split(',').map(unquoted) : [unquoted(value)]);

  const block: string[] = [];
  for (const line of lines.slice(starts[0] + 1)) {
    // A list may stand at the indentation of its key.
    if (!/^(\s|-(\s|$))/.test(line)) break;
    block.push(line);
  }
  const indent = Math.min(...block.map((line) => line.search(/\S/)));
  return checked(block.filter((line) => line.search(/\S/) === indent).map((line) => {
    const text = line.trim();
    return unquoted(text.startsWith('- ') ? text.slice(2) : text.replace(/:.*$/, ''));
  }));
}

function startsByItself(name: string, source: string): string[] {
  const allowed = [...NEVER_BY_ITSELF, ...(MAY_START_BY_ITSELF[name]?.triggers ?? [])];
  return triggersOf(name, source).filter((trigger) => !allowed.includes(trigger));
}

interface Job {
  id: string;
  body: string;
}

function jobsOf(name: string, source: string): Job[] {
  const text = withoutComments(source).join('\n');
  const start = text.indexOf('\njobs:\n');
  if (start === -1) throw new Error(`${name} has no top-level jobs: key.`);
  // Up to the next key of the file itself.
  const block = text.slice(start + '\njobs:\n'.length).split(/\n(?=\S)/)[0];
  return block.split(/\n(?= {2}\S)/).map((body) => {
    const header = /^ {2}([\w-]+):\s*(?:\n|$)/.exec(body);
    if (!header) throw new Error(`${name} writes a job in a shape this test cannot read.`);
    return { id: header[1], body };
  });
}

/** The condition of a job, a folded one on one line. */
function conditionOf(job: Job): string {
  const found = /^ {4}if: *(.*(?:\n {5,}.*)*)/m.exec(job.body);
  return found ? found[1].replace(/^[|>]-?/, '').replace(/\s+/g, ' ').replace(/^\$\{\{ (.*) \}\}$/, '$1').trim() : '';
}

/** What has to hold for the job to run: the parts of its condition that a plain `&&` joins. */
function requiredParts(job: Job): string[] {
  let depth = 0;
  let withoutGroups = '';
  for (const character of conditionOf(job)) {
    if (character === '(') depth += 1;
    if (depth === 0) withoutGroups += character;
    if (character === ')') depth -= 1;
  }
  // Text beside a `${{ }}` makes the whole condition a text, and GitHub takes that for true.
  if (withoutGroups.includes('||') || conditionOf(job).includes('${{')) return [];
  return withoutGroups.split('&&').map((part) => part.trim());
}

function isGuarded(job: Job): boolean {
  return requiredParts(job).includes(GUARD);
}

function needsOf(name: string, job: Job): string[] {
  const found = /^ {4}needs: *(.*(?:\n {4,}- .*)*)/m.exec(job.body);
  if (!found) return [];
  const needs = found[1].replace(/^\[(.*)\]\s*$/, '$1').split(/,|\n/).map((entry) => entry.replace(/^\s*- /, '').trim()).filter(Boolean);
  if (needs.length === 0 || needs.some((id) => !/^[\w-]+$/.test(id))) throw new Error(`${name} writes needs: in a shape this test cannot read.`);
  return needs;
}

/**
 * Whether a job cannot run in this repo. The guard stops it, or a job it waits for never runs. GitHub skips a job
 * with one skipped job before it, but not when its condition has a status function. Then it has to ask for the
 * success by name.
 */
function neverRunsHere(name: string, job: Job, jobs: Job[]): boolean {
  if (isGuarded(job)) return true;
  const asksForStatus = /\b(always|cancelled|failure|success)\s*\(/i.test(conditionOf(job));
  const required = requiredParts(job);
  return needsOf(name, job)
    .filter((id) => !asksForStatus || required.includes(`needs.${id}.result == 'success'`))
    .some((id) => jobs.some((other) => other.id === id && neverRunsHere(name, other, jobs)));
}

/** The jobs of a workflow that reaches outside and could run in this repo. */
function unguardedJobs(name: string, source: string): string[] {
  if (!REACHES_OUTSIDE.some((pattern) => pattern.test(withoutComments(source).join('\n')))) return [];
  const jobs = jobsOf(name, source);
  return jobs.filter((job) => !neverRunsHere(name, job, jobs) && !onlySaysNo(name, job)).map(({ id }) => id);
}

function replaceExactly(source: string, needle: string, replacement: string): string {
  if (!source.includes(needle)) throw new Error(`${JSON.stringify(needle)} is not in the source, so this case would prove nothing.`);
  return source.split(needle).join(replacement);
}

describe('no workflow starts by itself', () => {
  it('reads the workflows it is meant to guard', () => {
    expect(workflowNames()).toEqual(expect.arrayContaining(['ci.yml', 'cla.yml', 'codeql.yml', 'publish-protocol.yml', 'release.yml']));
    expect(triggersOf('deploy-demo.yml', readWorkflow('deploy-demo.yml'))).toEqual(['workflow_call', 'workflow_dispatch']);
  });

  it.each(workflowNames())('%s starts by hand only', (name) => {
    const source = readWorkflow(name);
    expect(
      startsByItself(name, source),
      `${name} would start by itself. Nothing in this repo does until the owner says so, and then it is named in MAY_START_BY_ITSELF.`,
    ).toEqual([]);
    expect(triggersOf(name, source)).toContain('workflow_dispatch');
  });

  it.each(['push', 'pull_request', 'pull_request_target', 'schedule', 'issue_comment', 'workflow_run', 'release', 'repository_dispatch'])(
    'catches %s put into a real workflow',
    (trigger) => {
      const regressed = replaceExactly(readWorkflow('ci.yml'), '\non:\n', `\non:\n  ${trigger}:\n    branches: [main]\n`);
      expect(startsByItself('ci.yml', regressed)).toEqual([trigger]);
    },
  );

  it.each([
    ['on: push\n', ['push']],
    ['"on": [push, \'workflow_dispatch\']\n', ['push', 'workflow_dispatch']],
    ["'on':\n  - push # by itself\n  - workflow_dispatch\n", ['push', 'workflow_dispatch']],
    ['on:\n- push\njobs:\n', ['push']],
    ['on:\n    # a note\n    schedule:\n        - cron: "1 2 * * *"\n    workflow_dispatch:\njobs:\n', ['schedule', 'workflow_dispatch']],
  ])('reads %j', (source, triggers) => {
    expect(triggersOf('example.yml', source)).toEqual(triggers);
  });

  it.each(['jobs:\n', 'on:\njobs:\n', 'on: { push: {} }\n', 'on: [push,\n  schedule]\n', 'on: push\non: schedule\n', 'on:\n- workflow_dispatch\n-\n  push\njobs:\n'])('refuses %j, which it cannot read', (source) => {
    expect(() => triggersOf('example.yml', source)).toThrow(/example\.yml/);
  });

  it('has no Dependabot config, which opens pull requests without any workflow', () => {
    const github = path.dirname(WORKFLOWS_DIR);
    expect(fs.readdirSync(github).filter((name) => /^dependabot\.ya?ml$/.test(name))).toEqual([]);
  });
});

describe('a workflow that publishes, signs or writes refuses to run in this repo', () => {
  it('finds them', () => {
    const reaching = workflowNames().filter((name) => REACHES_OUTSIDE.some((pattern) => pattern.test(withoutComments(readWorkflow(name)).join('\n'))));
    expect(reaching).toEqual(['cla.yml', 'deploy-demo.yml', 'publish-protocol.yml', 'release.yml', RELEASE_WORKFLOW, 'signing-credentials.yml'].sort());
  });

  it('lets the job that says no run here only while it takes nothing', () => {
    const source = readWorkflow(SAYS_NO.workflow);
    expect(unguardedJobs(SAYS_NO.workflow, source)).toEqual([]);
    expect(unguardedJobs('another.yml', source)).toEqual([SAYS_NO.job]);
    const [none, first] = ['    permissions: {}\n', '      - name: Refuse any other\n'];
    for (const [from, to] of [[none, ''], [none, '    permissions:\n      contents: read\n'], [first, `      - uses: somebody/else@v1\n${first}`], [first, `      - run: echo "\${{ secrets.APPLE_ID }}"\n${first}`]]) {
      expect(unguardedJobs(SAYS_NO.workflow, replaceExactly(source, from, to)), to).toEqual([SAYS_NO.job]);
    }
    expect(unguardedJobs(SAYS_NO.workflow, replaceExactly(source, `    needs: [right-repo]\n    if: ${GUARD}\n`, ''))).toEqual(['ready']);
  });

  it.each(workflowNames())('%s has no job that could', (name) => {
    expect(unguardedJobs(name, readWorkflow(name)), `Give each of these jobs in ${name} the condition ${GUARD}.`).toEqual([]);
  });

  it('catches the guard taken off a real job', () => {
    const release = replaceExactly(readWorkflow('release.yml'), `  preflight-signing:\n    if: ${GUARD}\n`, '  preflight-signing:\n');
    expect(unguardedJobs('release.yml', release)).toEqual(['preflight-signing']);
    const protocol = replaceExactly(readWorkflow('publish-protocol.yml'), `    if: ${GUARD}\n`, '');
    expect(unguardedJobs('publish-protocol.yml', protocol)).toEqual(['publish-protocol']);
  });

  it('catches a new workflow that publishes', () => {
    const source = 'on: workflow_dispatch\njobs:\n  out:\n    runs-on: ubuntu-24.04\n    steps:\n      - run: npm publish\n';
    expect(unguardedJobs('new.yml', source)).toEqual(['out']);
  });

  it.each([
    '    permissions: write-all',
    '    permissions: { contents: write }',
    '    permissions:\n      issues: write ',
    '    permissions:\n      contents: "write"',
    "    env:\n      TOKEN: ${{ secrets['NPM_TOKEN'] }}",
    '    env:\n      ALL: ${{ toJSON(secrets) }}',
    '    steps:\n      - run: npm -w packages/protocol publish',
    '    steps:\n      - run: npm run publish',
    '    steps:\n      - run: npm run package -- --publish always',
  ])('sees that %j reaches outside', (body) => {
    expect(unguardedJobs('new.yml', `on: workflow_dispatch\njobs:\n  out:\n${body}\n`)).toEqual(['out']);
  });

  it.each([
    '    permissions:\n      security-events: write',
    '    env:\n      TOKEN: ${{ secrets.GITHUB_TOKEN }}',
    '    steps:\n      - run: npm run package -- --publish never',
  ])('leaves %j alone', (body) => {
    expect(unguardedJobs('new.yml', `on: workflow_dispatch\njobs:\n  out:\n${body}\n`)).toEqual([]);
  });

  it.each([
    ['needs: a', []],
    ['needs: [a, open]', []],
    ['needs:\n      - a', []],
    ["needs: [a]\n    if: always() && needs.a.result == 'success'", []],
    ['needs: [open]', ['b']],
    ['needs: [a]\n    if: always()', ['b']],
    ['needs: [a]\n    if: ${{ !cancelled() }}', ['b']],
    ["needs: [a]\n    if: always() && needs.a.result != 'failure'", ['b']],
    ["needs: [a]\n    if: always() && (needs.a.result == 'success' || needs.a.result == 'skipped')", ['b']],
    ["needs: [a, open]\n    if: always() && needs.open.result == 'success'", ['b']],
  ])('judges a job that waits for a guarded one with %j', (head, unguarded) => {
    const source = `on: workflow_dispatch\njobs:\n  a:\n    if: ${GUARD}\n  open:\n    runs-on: ubuntu-24.04\n  b:\n    ${head}\n    steps:\n      - run: npm publish\n`;
    expect(unguardedJobs('new.yml', source)).toEqual(['open', ...unguarded]);
  });

  it('catches a draft release that no longer waits for the success of a guarded job', () => {
    const loose = replaceExactly(
      replaceExactly(readWorkflow('release.yml'), "needs.preflight-symbols.result == 'success'", "needs.preflight-symbols.result != 'failure'"),
      "needs.preflight-signing.result == 'success'", "needs.preflight-signing.result != 'failure'");
    expect(unguardedJobs('release.yml', loose)).toContain('create-draft-release');
  });

  it.each(['  "b":\n', '  b: { runs-on: ubuntu-24.04 }\n'])('refuses the second job %j, which it cannot read', (header) => {
    const source = `on: workflow_dispatch\njobs:\n  a:\n    if: ${GUARD}\n${header}    steps:\n      - run: npm publish\n`;
    expect(() => unguardedJobs('new.yml', source)).toThrow(/new\.yml/);
  });

  it('reads a second job with a space after its name', () => {
    const source = `on: workflow_dispatch\njobs:\n  a:\n    if: ${GUARD}\n  b: \n    steps:\n      - run: npm publish\n`;
    expect(unguardedJobs('new.yml', source)).toEqual(['b']);
  });

  it.each([
    [GUARD, true],
    [`\${{ ${GUARD} }}`, true],
    [`github.event_name == 'workflow_dispatch' && ${GUARD}`, true],
    [`${GUARD} && (always() || failure())`, true],
    [`always() || ${GUARD}`, false],
    [`(always() || ${GUARD})`, false],
    [`!(${GUARD})`, false],
    ["github.repository != 'Kangentic/kangentic'", false],
    [`\${{ always() }} && ${GUARD}`, false],
  ])('judges the condition %s', (condition, guarded) => {
    expect(isGuarded({ id: 'job', body: `  job:\n    if: ${condition}\n    steps:` })).toBe(guarded);
  });
});
