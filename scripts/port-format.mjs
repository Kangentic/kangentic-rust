// Formats the Rust code of every crate:
//
//   node scripts/port-format.mjs [--check]     --check changes nothing, and fails when a file is not formatted
//
// `cargo fmt --all` names every source file in one command. With this many crates that is more than Windows takes
// from the path of a worktree, and it formats nothing. So it goes by groups. All of them are looked at side by side. Only one
// at a time writes, because some crates share a file by `#[path]`, and another group could read it half written.
import { execFile, execFileSync } from 'node:child_process';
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

const answerOf = (ended) => ({
  text: ended.map(({ text }) => text).join(''),
  failed: ended.filter(({ isGood }) => !isGood).map(({ label }) => label),
});

/** Looks at all groups at the same time. Gives back what each said, in their order, and the names of those that are not formatted. */
export async function checkAll(names, start) {
  return answerOf(await Promise.all(formatCommands(names, { check: true }).map(async ({ label, args }) => ({ label, ...await start(args) }))));
}

/** Formats the groups that need it, one after another. */
export async function formatAll(names, start) {
  const { failed } = await checkAll(names, start);
  const ended = [];
  for (const { label, args } of formatCommands(names)) {
    if (failed.includes(label)) ended.push({ label, ...await start(args) });
  }
  return answerOf(ended);
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
  const check = process.argv.includes('--check');
  const options = { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 };
  const names = JSON.parse(execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1'], options)).packages.map(({ name }) => name);
  const start = (args) => new Promise((resolve) => {
    execFile('cargo', args, options, (error, said, complaint) => resolve({ isGood: !error, text: said + complaint || (error?.message ?? '') }));
  });
  const { text, failed } = await (check ? checkAll : formatAll)(names, start);
  process.stdout.write(text);
  if (failed.length > 0) console.log(`Failed: ${failed.join('; ')}`);
  else console.log(check ? `${names.length} crates are formatted.` : `Formatted ${names.length} crates.`);
  process.exitCode = failed.length === 0 ? 0 : 1;
}
