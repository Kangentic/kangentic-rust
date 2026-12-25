// Formats the Rust code of every crate:
//
//   node scripts/port-format.mjs
//
// `cargo fmt --all` names every source file in one command. With this many crates that is more than Windows takes
// from the path of a worktree, and it formats nothing. port-check.mjs checks the same groups.
import { execFileSync, spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const AT_ONCE = 20;

/** The arguments for `cargo`, one list for each group of crates. */
export function formatCommands(names, { check = false } = {}) {
  const commands = [];
  for (let start = 0; start < names.length; start += AT_ONCE) {
    const group = names.slice(start, start + AT_ONCE);
    commands.push({
      label: `format, crates ${start + 1} to ${start + group.length} of ${names.length}`,
      args: ['fmt', ...(check ? ['--check'] : []), ...group.flatMap((name) => ['-p', name])],
    });
  }
  return commands;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
  const metadata = execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1'], { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
  const names = JSON.parse(metadata).packages.map(({ name }) => name);
  const failed = formatCommands(names).filter(({ args }) => spawnSync('cargo', args, { cwd: root, stdio: 'inherit' }).status !== 0);
  console.log(failed.length === 0 ? `Formatted ${names.length} crates.` : `Failed: ${failed.map(({ label }) => label).join('; ')}`);
  process.exitCode = failed.length === 0 ? 0 : 1;
}
