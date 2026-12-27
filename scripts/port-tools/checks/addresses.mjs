/**
 * Every address outside of this computer that a program asks for while its features run. The container has no network, so
 * nothing gets there. Neither program is told to keep quiet: the port has to do that by itself.
 */
import fs from 'node:fs';
import path from 'node:path';
import { sleep } from '../../port-bench/cdp.mjs';
import { watchOutside } from '../outside.mjs';
import { git, makeHome, makeProject, openProject, startProgram } from '../program.mjs';
import { report } from '../stored.mjs';

const PRELOAD = path.join(import.meta.dirname, '..', 'original-outside.cjs');
/** `AGENTS.md`: analytics and Sentry stay off in every build of the port. */
const QUIET = 'the port sends no analytics and no error reports';
/** Its search for name servers, its test for IPv6, and its own updates. The page of the port runs in a browser here too. */
const CHROMIUM = 'Chromium asks this for itself';
const KNOWN = [
  [/analytics\.kangentic\.com/, QUIET], [/sentry\.io/, QUIET],
  [/:53$/, CHROMIUM], [/2001:4860:4860::8888:443$/, CHROMIUM], [/\.gvt1\.com$/, CHROMIUM],
];
/** The original reads three of these as "do not send", and as a test it asks for no news. */
const NOT_TOLD = { NODE_ENV: 'production', KANGENTIC_TELEMETRY: undefined, KANGENTIC_ERROR_REPORTING: undefined, KANGENTIC_ANNOUNCEMENTS_URL: undefined };

/** Each feature that reaches out, by the call of the page behind it. A refusal is as good: only the address counts. */
const FEATURES = [
  ['a look for an update', 'updater.checkForUpdate', ['manual']],
  ['the release notes', 'updater.getReleaseHistory', []],
  ['the news', 'announcements.getHistory', []],
  ['the models for dictation', 'dictation.downloadModel', [{ engine: 'local' }]],
  ['GitHub issues', 'backlog.importReconcile', [{ source: 'github_issues', repository: 'example/example', state: 'open' }]],
  ['Linear', 'backlog.linear.setApiKey', [{ apiKey: 'lin_api_box' }]],
  ['Linear, a sign-in', 'backlog.linear.signIn', []],
  ['Trello', 'backlog.trello.connect', [{ kind: 'own-key', apiKey: 'box', token: 'box' }]],
  ['Asana', 'backlog.asana.setPat', [{ token: 'box' }]],
  ['Jira', 'backlog.jira.detectSite', ['example.atlassian.net']],
  ['GitLab', 'backlog.gitlab.detectServer', ['https://gitlab.com/example']],
  ['GitLab, a token', 'backlog.gitlab.connectToken', [{ site: 'https://gitlab.com', token: 'box' }]],
  ['Bitbucket', 'backlog.bitbucket.detectServer', ['https://bitbucket.org/example']],
  ['Bitbucket, a token', 'backlog.bitbucket.connectToken', [{ site: 'https://bitbucket.org', email: 'compare@example.invalid', token: 'box' }]],
  ['the remote of the repository', 'git.prefetchRemotes', ['<project>']],
  ['the relay for phones', 'mobile.testRelay', ['wss://relay.kangentic.com']],
];

async function play(kind, { home, folder, work }) {
  const outside = watchOutside(work, `addresses-${kind}`);
  const preload = kind === 'original' ? PRELOAD : undefined;
  const program = await startProgram(kind, home, { preload, environment: { ...outside.environment, ...NOT_TOLD } });
  const said = {};
  const pages = new Set();
  try {
    program.page.context().on('request', (request) => {
      const { protocol, hostname } = new URL(request.url());
      if (/^(https?|wss?):$/.test(protocol) && !['localhost', '127.0.0.1'].includes(hostname)) pages.add(hostname);
    });
    // Only what is new since the last look.
    const before = new Set();
    const since = () => {
      const now = Object.keys(outside.asked()).filter((address) => !before.has(address));
      now.forEach((address) => before.add(address));
      return Object.fromEntries(now.sort().map((address) => [address, 'asked']));
    };
    await openProject(program, folder);
    await sleep(20_000);
    said['the start, and 20 seconds of nothing'] = since();
    for (const [what, call, given] of FEATURES) {
      const values = given.map((value) => (value === '<project>' ? folder : value));
      await Promise.race([program.page.evaluate(([name, words]) => {
        const steps = name.split('.');
        const method = steps.pop();
        const owner = steps.reduce((at, step) => at[step], window.electronAPI);
        return Promise.resolve(owner[method](...words)).then(() => undefined, () => undefined);
      }, [call, values]), sleep(12_000)]);
      await sleep(500);
      said[what] = since();
    }
    await program.page.evaluate(async () => {
      const api = window.electronAPI;
      await api.config.set({ mobileBridge: { enabled: true, relayMode: 'hosted' }, knowledgeGraph: { enabled: true, indexingEnabled: true } });
      const project = await api.projects.getCurrent();
      const [lane] = await api.swimlanes.list(project.id);
      const task = await api.tasks.create({ title: 'Has a pull request', description: '', swimlane_id: lane.id }, project.id);
      await api.tasks.update({ id: task.id, pr_url: 'https://github.com/example/example/pull/1', pr_number: 1 }, project.id);
      await api.tasks.resolvePr?.(task.id, project.id).catch(() => undefined);
    });
    await sleep(15_000);
    said['phones, search by meaning and a pull request'] = since();
    said['the page itself'] = Object.fromEntries([...pages].sort().map((address) => [address, 'asked']));
    said['by whom'] = outside.asked();
  } finally {
    await program.close();
  }
  return said;
}

export async function checkAddresses({ work, say, count }) {
  const base = path.join(work, 'addresses-base');
  const home = path.join(work, 'addresses-home');
  makeHome(home, { autoUpdate: true, git: { worktreesEnabled: false, autoFetch: true, prAutoRefresh: true } });
  const folder = makeProject(home, 'Harbor');
  git(folder, 'remote', 'add', 'origin', 'https://github.com/example/example.git');
  fs.cpSync(home, base, { recursive: true });
  const results = {};
  for (const kind of ['original', 'port']) {
    fs.rmSync(home, { recursive: true, force: true });
    fs.cpSync(base, home, { recursive: true });
    results[kind] = await play(kind, { home, folder, work });
  }
  for (const [kind, { 'by whom': all }] of Object.entries(results)) {
    for (const [address, by] of Object.entries(all).sort()) say(`ASKED   ${kind}: ${address} (${by.join(', ')})`);
  }
  // `KNOWN` excuses such an address wherever the two differ, and the port may ask for none.
  const { 'by whom': byWhom, 'the page itself': byPage } = results.port;
  const counters = [...Object.keys(byWhom), ...Object.keys(byPage)].filter((address) => KNOWN.some(([pattern, reason]) => reason === QUIET && pattern.test(address)));
  count(report('addresses: the port asks for no analytics and no error reports', [], counters));
  for (const [what, addresses] of Object.entries(results.original)) {
    if (what !== 'by whom') count(report(`addresses: ${what}`, addresses, results.port[what], KNOWN));
  }
}
