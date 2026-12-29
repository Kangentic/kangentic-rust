// Builds the outside libraries of all jobs of one system, and none of our crates. The workflow saves that as the cache of `main`,
// which every pull request reads. `only-libraries.rs` says how our crates are kept out.
//
// So nothing has to be taken out of `target` before it is saved, and what is saved was built to the end.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { clippySteps, groupsOf, PROGRAMS, testSteps } from './steps.mjs';

/** What the container compiles, in the same words as scripts/port-box/inside.mjs. */
const IN_CONTAINER = [
  { label: 'all crates', command: 'cargo', args: ['build', '--workspace', '--tests'] },
  { label: 'the programs of the end to end tests', command: 'cargo', args: ['build', ...PROGRAMS.flatMap((name) => ['-p', name])] },
];

/** The builds of the jobs, each once. Only Linux has clippy and the container. */
export function librarySteps(crates, platform = process.platform) {
  const jobs = [...groupsOf(crates).flatMap((group) => testSteps(group)), ...(platform === 'linux' ? [...IN_CONTAINER, ...clippySteps(crates)] : [])];
  const builds = jobs.filter(({ command, args }) => command === 'cargo' && !args.includes('--doc') && !args.includes('--example'))
    .map(({ label, args }) => {
      const words = args.includes('--') ? args.slice(0, args.indexOf('--')) : args;
      // Clippy takes the place of the compiler for our crates only. For a library it is `cargo check`.
      const command = words[0] === 'clippy' ? 'check' : 'build';
      const rest = words.slice(1).filter((word) => !['--no-fail-fast', '--keep-going'].includes(word));
      return { label: `libraries of: ${label}`, command: 'cargo', args: [command, ...rest, '--keep-going'] };
    });
  const seen = new Set();
  return builds.filter(({ args }) => !seen.has(args.join(' ')) && seen.add(args.join(' ')));
}

/** The same builds for our own crates. What clippy says is not kept, so it is not among them. */
export const ownSteps = (crates, platform = process.platform) => librarySteps(crates, platform).filter(({ args }) => args[0] === 'build')
  .map((step) => ({ ...step, label: step.label.replace('libraries of', 'our crates of') }));

/** Compiles the stand-in, and gives back its place. */
export function makeRefuser(root) {
  const program = path.join(root, 'dist', 'port-ci', `only-libraries${process.platform === 'win32' ? '.exe' : ''}`);
  fs.mkdirSync(path.dirname(program), { recursive: true });
  execFileSync('rustc', ['--edition', '2024', path.join(root, 'scripts', 'port-ci', 'only-libraries.rs'), '-o', program], { stdio: 'inherit' });
  return program;
}

/** What Cargo ends with when something did not compile. */
const NOT_COMPILED = 101;

/**
 * The outside libraries that did not compile, or whose build script failed. Our crates are refused, so Cargo always ends with an
 * error. A text without one refusal is an error too: then the build stopped before it began. So is another status than the one of
 * a refusal: then somebody ended Cargo, and it has not built them all.
 */
export function brokenLibraries({ status, text }, ours) {
  const failed = [...text.matchAll(/^error: (?:could not compile|failed to run custom build command for) `([^`\s]+)/gm)].map(([, name]) => name);
  if (failed.length === 0 || status !== NOT_COMPILED) return ['the build itself'];
  return [...new Set(failed.filter((name) => !ours.has(name)))];
}

/** The same for a build of ours, in which only programs and tests are refused. */
export function brokenCrates({ status, text }) {
  if (!text.includes('error: no program is built here') || status !== NOT_COMPILED) return ['the build itself'];
  return [...new Set([...text.matchAll(/^error: (?:could not compile `([^`\s]+)` \(lib\)|failed to run custom build command for `([^`\s]+))/gm)].map(([, lib, script]) => lib ?? script))];
}
