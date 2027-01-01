/**
 * The workflow of a release cannot be tried here, because the certificates are in the desktop repo. What it asks and what it refuses is
 * held here on answers as GitHub gives them, and its text is read for the ways in which a release went out wrong before.
 */
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { describe, expect, it, vi } from 'vitest';
import { ACCOUNTS, filesOf, isHigher, missingAccounts, whyNotDrafted, whyNotReady, whyNotWhole } from '../../scripts/port-release.mjs';
import { OLDEST_MACOS, releaseFile } from '../../scripts/port-release-files.mjs';
import { darwinVersionForMacos } from '../../scripts/patch-mac-update-info.js';
import { staySignedIn } from '../../scripts/port-sign-windows.mjs';
import { readWorkflow } from './helpers/read-workflow';
import { RELEASE_WORKFLOW } from './helpers/release-workflow';

const ROOT = path.resolve(__dirname, '..', '..');
const read = (file: string): string => fs.readFileSync(path.join(ROOT, file), 'utf8');
const workflow = readWorkflow(RELEASE_WORKFLOW);
const jobs = Object.fromEntries(workflow.slice(workflow.indexOf('\njobs:\n') + 7).replace(/^ *#.*\n/gm, '').split(/\n(?= {2}[a-z][\w-]*:\n)/)
  .map((body) => [/^\s*([\w-]+):/.exec(body)![1], body]));

describe('whether a checkout can become a release', () => {
  const good = { version: '0.75.0', manifest: '[workspace.package]\nversion = "0.75.0"\n', guard: 'pub struct RunGuard;', newest: '0.74.0', notes: '## Features' };

  it('says yes to a higher version that nothing keeps back', () => {
    expect(whyNotReady(good)).toEqual([]);
  });

  it('says no as long as the app stays away from the data of its users', () => {
    const guard = read('crates/shared/run-guard/src/lib.rs');
    expect(whyNotReady({ ...good, guard })).toEqual([expect.stringContaining('A maintainer takes these limits out first')]);
    expect(whyNotReady({ ...good, guard: undefined })).toHaveLength(1);
    // Either limit alone would keep a released app from its users, and both names are still in that crate.
    for (const limit of ['check_project', 'live_data_dirs', 'LiveDataDir']) {
      expect(guard).toContain(limit);
      expect(whyNotReady({ ...good, guard: `fn left() { ${limit}; }` }), limit).toHaveLength(1);
    }
  });

  it.each([
    ['another version than the one asked for', { manifest: '[workspace.package]\nversion = "0.74.0"\n' }, 'Cargo.toml has the version 0.74.0, and not 0.75.0'],
    ['a version that people have', { newest: '0.75.0' }, 'people have 0.75.0'],
    ['a lower one', { newest: '0.100.0' }, 'people have 0.100.0'],
    ['no answer about what people have', { newest: undefined }, 'nobody says which version people have'],
    ['no notes', { notes: ' \n' }, 'RELEASE_NOTES.md is empty'],
  ])('says no to %s', (_what, wrong, said) => {
    expect(whyNotReady({ ...good, ...wrong })).toEqual([expect.stringContaining(said)]);
  });

  it('takes no word that is not a version', () => {
    for (const version of ['', 'v0.75.0', '0.75', '0.75.0-beta', '0.75.0"; rm']) expect(whyNotReady({ ...good, version }), version).toEqual([expect.stringContaining('is not a version')]);
  });

  it('compares by number', () => {
    expect([['0.75.0', '0.74.9'], ['0.100.0', '0.99.0'], ['1.0.0', '0.99.9'], ['0.74.0', '0.74.0'], ['0.9.0', '0.10.0']].map(([one, other]) => isHigher(one, other))).toEqual([true, true, true, false, false]);
  });
});

describe('the accounts of a release', () => {
  it('are named, all that are missing at once, and never with a value', () => {
    const all = Object.fromEntries(Object.keys(ACCOUNTS).map((name) => [name, `value of ${name}`]));
    expect(missingAccounts(all)).toEqual([]);
    const said = missingAccounts({ ...all, APPLE_ID: '', AZURE_CLIENT_ID: ' ' });
    expect(said).toEqual([expect.stringMatching(/^APPLE_ID is not set/), expect.stringMatching(/^AZURE_CLIENT_ID is not set/)]);
    expect(said.join('')).not.toContain('value of');
  });

  it('are all asked for in the first job that may see them', () => {
    const given = [...`${workflow.slice(0, workflow.indexOf('\njobs:\n'))}${jobs.ready}`.matchAll(/^ +(\w+): \$\{\{ (?:secrets|vars)\.(\w+) \}\}$/gm)];
    expect(given.every(([, name, from]) => name === from)).toBe(true);
    expect(given.map(([, name]) => name).sort()).toEqual(Object.keys(ACCOUNTS).sort());
    // Whatever a later job takes, this one has asked for.
    const taken = [...workflow.matchAll(/\b(?:secrets|vars)\.(\w+)/g)].map(([, name]) => name);
    expect(taken.filter((name) => !(name in ACCOUNTS))).toEqual([]);
  });
});

describe('the files of a release', () => {
  const files = filesOf('0.75.0');
  const sizes = Object.fromEntries(files.map((name, at) => [name, at + 1]));
  const drafted = (more = {}) => ({ id: 7, tag_name: 'v0.75.0', draft: true, assets: files.map((name, at) => ({ name, size: at + 1, state: 'uploaded' })), ...more });

  it('are a package for each system and processor, and a feed for each updater', () => {
    expect(files).toEqual([
      'Kangentic-0.75.0-arm64-mac.zip', 'Kangentic-0.75.0-arm64.dmg', 'Kangentic-0.75.0-x64-mac.zip', 'Kangentic-0.75.0-x64.dmg', 'Kangentic-Setup-0.75.0.exe',
      'kangentic-0.75.0-1.aarch64.rpm', 'kangentic-0.75.0-1.x86_64.rpm', 'kangentic_0.75.0_amd64.deb', 'kangentic_0.75.0_arm64.deb',
      'latest-linux-arm64.yml', 'latest-linux.yml', 'latest-mac.yml', 'latest.yml',
    ]);
  });

  it('come from the packages that the jobs hand over', () => {
    const { released } = JSON.parse(read('crates/main/program/identity.json'));
    const built = ['Kangentic_0.75.0_x64-setup.exe', ...['aarch64', 'x64'].flatMap((processor) => ['zip', 'dmg'].map((kind) => `Kangentic_0.75.0_${processor}.${kind}`)), ...['amd64', 'arm64'].map((processor) => `Kangentic_0.75.0_${processor}.deb`), ...['x86_64', 'aarch64'].map((processor) => `Kangentic-0.75.0-1.${processor}.rpm`)];
    const made = built.map((name) => releaseFile(name, released)!);
    expect([...new Set(made.flatMap(({ name, feed }) => [name, feed]))].filter(Boolean).sort()).toEqual(files);
  });

  it('are offered to no Mac on which the app does not open', () => {
    const { bundle } = JSON.parse(read('crates/app/tauri.macos.conf.json'));
    expect(OLDEST_MACOS).toBe(darwinVersionForMacos(bundle.macOS.minimumSystemVersion));
  });

  it('are refused when one is missing or too many', () => {
    expect(whyNotWhole('0.75.0', files)).toEqual([]);
    expect(whyNotWhole('0.75.0', [...files.filter((name) => name !== 'latest-mac.yml'), 'notes.txt'])).toEqual(['latest-mac.yml is missing', 'notes.txt is no file of a release']);
  });

  it('are compared with what GitHub has', () => {
    const wrong = (releases: object[]) => whyNotDrafted(releases, 'v0.75.0', sizes);
    expect(wrong([drafted(), { ...drafted(), tag_name: 'v0.74.0' }])).toEqual([]);
    expect(wrong([])).toEqual(['GitHub has 0 releases for v0.75.0, and not one']);
    expect(wrong([drafted(), drafted({ id: 8 })])).toEqual(['GitHub has 2 releases for v0.75.0, and not one']);
    expect(wrong([drafted({ draft: false })])).toEqual(['v0.75.0 is published already']);
    const [first, second, ...others] = drafted().assets;
    expect(wrong([drafted({ assets: [{ ...first, state: 'starter' }, { ...second, size: 0 }, ...others] })])).toEqual([first, second].map(({ name }) => `GitHub has ${name} not, or not whole`));
    expect(wrong([drafted({ assets: [first, second, ...others, { name: 'more', size: 1, state: 'uploaded' }] })])).toEqual(['the draft has 14 files, and not 13']);
  });
});

describe('the sign-in at Azure', () => {
  const now = () => 1_000_000_000;
  const at = (minutes: number) => String((now() + minutes * 60_000) / 1000);
  const environment = { ACTIONS_ID_TOKEN_REQUEST_URL: 'a', ACTIONS_ID_TOKEN_REQUEST_TOKEN: 'b', AZURE_CLIENT_ID: 'c', AZURE_TENANT_ID: 'd' };
  const expiries = (...answers: string[]) => () => answers.shift() ?? '';

  it('is made again when little of it is left, and only then', async () => {
    const signIn = vi.fn(async () => undefined);
    expect(await staySignedIn({ environment: {}, expiry: expiries(at(30)), signIn, now })).toBe('still signed in');
    expect(signIn).not.toHaveBeenCalled();
    for (const left of [at(5), at(-5), '']) expect(await staySignedIn({ environment, expiry: expiries(left, at(60)), signIn, now })).toBe('signed in');
    expect(signIn).toHaveBeenCalledTimes(3);
  });

  it('stops the build when it cannot be made, or gives no right to sign', async () => {
    const signIn = async () => undefined;
    await expect(staySignedIn({ environment: { ...environment, AZURE_CLIENT_ID: '' }, expiry: expiries(''), signIn, now })).rejects.toThrow('nobody set AZURE_CLIENT_ID');
    await expect(staySignedIn({ environment, expiry: expiries('', ''), signIn, now })).rejects.toThrow('gives no token for signing');
    await expect(staySignedIn({ environment, expiry: expiries(''), signIn: async () => { throw new Error('refused'); }, now })).rejects.toThrow('refused');
  });
});

describe('the workflow of a release', () => {
  const guard = "    if: github.repository == 'Kangentic/kangentic'\n";
  const needs = (id: string) => /^ {4}needs: \[(.*)\]$/m.exec(jobs[id])?.[1].split(', ') ?? [];

  // Windows has a program of this name that starts a Linux, or none.
  it.skipIf(process.platform === 'win32')('refuses any other repo in its first job, with a sentence', () => {
    const script = /run: \|\n((?: {10}.*\n)+)/.exec(jobs['right-repo'])![1].replace(/^ {10}/gm, '');
    const inRepo = (name: string) => spawnSync('bash', ['-c', script], { encoding: 'utf8', env: { ...process.env, GITHUB_REPOSITORY: name } });
    expect(inRepo('Kangentic/kangentic-rust')).toMatchObject({ status: 1, stdout: expect.stringContaining('::error::Releases are made in Kangentic/kangentic only') });
    expect(inRepo('Kangentic/kangentic').status).toBe(0);
  });

  it('takes nothing in its first job', () => {
    expect(jobs['right-repo']).toContain('    permissions: {}\n');
    expect(jobs['right-repo']).not.toMatch(/uses:|secrets|\$\{\{/);
  });

  it('lets every other job wait for a yes, one after the other', () => {
    const { 'right-repo': _first, ...others } = jobs;
    for (const [id, body] of Object.entries(others)) expect(body, id).toContain(guard);
    expect(Object.fromEntries(Object.keys(jobs).map((id) => [id, needs(id)]))).toEqual({
      'right-repo': [], ready: ['right-repo'], pages: ['ready'], linux: ['pages'], windows: ['pages'], macos: ['pages'], draft: ['linux', 'windows', 'macos'],
    });
    // Any of these lets a job run after a no.
    expect(workflow).not.toMatch(/always\(\)|cancelled\(\)|failure\(\)|continue-on-error/);
  });

  it('asks whether every level passed, whether it is a new version and whether the accounts are there, before it builds', () => {
    for (const command of ['port-ci/may-ship.mjs', 'port-release.mjs ready "$VERSION"', 'port-release.mjs accounts']) expect(jobs.ready).toContain(command);
    expect(jobs.ready).toContain('WHOM: users');
  });

  it('installs the packages of Linux on four systems before it hands them over', () => {
    const before = jobs.linux.slice(0, jobs.linux.indexOf('Hand them over'));
    for (const install of [
      'fedora:latest dnf install -y --nogpgcheck', 'opensuse/tumbleweed:latest zypper --non-interactive --no-gpg-checks install',
      'debian:stable sh -c \'apt-get update -qq && apt-get install -y "$0"\'', 'ubuntu:24.04 sh -c \'apt-get update -qq && apt-get install -y "$0"\'',
    ]) expect(before).toContain(install);
  });

  it('makes one draft and publishes nothing, and only that job may write', () => {
    expect(workflow.match(/contents: write/g)).toHaveLength(1);
    expect(jobs.draft).toContain('contents: write');
    const written = `${workflow}${read('scripts/port-release.mjs')}`;
    expect(written).toContain("'--draft'");
    expect(written).not.toMatch(/--draft=false|git push|git tag|gh release edit|npm publish/);
  });

  it('gives each secret only to the step or the system that needs it', () => {
    for (const id of ['right-repo', 'pages', 'draft']) expect(jobs[id], id).not.toContain('secrets.');
    expect(jobs.linux).not.toMatch(/APPLE|AZURE/);
    expect(jobs.windows).not.toContain('APPLE');
    expect(jobs.macos).not.toContain('AZURE');
    expect(workflow.slice(0, workflow.indexOf('\njobs:\n'))).not.toContain('secrets.');
    expect(jobs.windows).toContain('environment: release-windows');
  });

  it('builds and signs with the commands that the trial of the installers plays', () => {
    const trial = readWorkflow('rust-installers.yml');
    for (const command of ['node scripts/port-box.mjs package --built-screens', 'node scripts/port-ci.mjs installer', 'cargo run -p kangentic-app -- screens --small']) {
      expect(trial).toContain(command);
      expect(workflow).toContain(command);
    }
    expect(workflow.match(/installer --release/g)).toHaveLength(2);
    expect(workflow.match(/port-symbols\.mjs upload/g)).toHaveLength(3);
  });

  it('is pinned, fixed in its systems and limited in time', () => {
    const used = [...workflow.matchAll(/uses: (\S+)/g)].map(([, name]) => name);
    expect(used.filter((name) => !name.startsWith('./') && !/@[0-9a-f]{40}$/.test(name))).toEqual([]);
    for (const [id, body] of Object.entries(jobs)) expect(body, id).toMatch(/^ {4}timeout-minutes: \d+$/m);
    const commands = [...workflow.matchAll(/^ *(?:- )?run: (?:\|\n((?: {8,}.*\n)+)|(.*))$/gm)].map(([, block, line]) => block ?? line);
    expect(commands.length).toBeGreaterThan(12);
    // What a person typed is a variable, and never a part of a command.
    expect(commands.filter((command) => command.includes('${{'))).toEqual([]);
  });
});
