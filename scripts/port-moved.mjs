// How much of a commit is more than a move. For a commit that moves many files, so that nobody has to read all of them.
//
//   node scripts/port-moved.mjs <commit>...          the numbers of each commit
//   node scripts/port-moved.mjs <commit> --show      and every piece that is only before or only after it
//
// It takes all Rust files below crates/ that the commit changed, cuts them into pieces at `;`, `{`, `}` and at a comma that ends a line, and
// compares the two piles. Where a piece lies does not count, and neither do imports, `mod` lines, the modules in front of a name, `pub`, comments and
// line breaks. So a commit that only moves has the same pile before and after it. What is left is worth reading. Two pieces that changed places are
// not seen.
import { execFileSync } from 'node:child_process';
import { pathToFileURL } from 'node:url';

const git = (...args) => execFileSync('git', args, { encoding: 'utf8', maxBuffer: 1 << 30 });

/** Stands for a space in a text, which is no line break and counts. */
const SPACE = '\0';

/** What a file says, without what a move changes. A type in front of a name stays, because another type is another thing. */
export function pieces(text) {
  return text.replace(/\r/g, '').split('\n').filter((line) => !/^\s*\/\//.test(line)).join('\n')
    .replace(/'"'|"(?:[^"\\\n]|\\[^\n])*"/g, (words) => words.replaceAll(' ', SPACE))
    .replace(/^\s*(pub(\([^)]*\))?\s+)?use\s[^;]*;/gm, '')
    .replace(/^\s*(pub(\([^)]*\))?\s+)?mod\s+\w+;/gm, '')
    .replace(/\bpub(\([^)]*\))?\s+/g, '')
    .replace(/\b(crate|super|self|kangentic_\w+)(\s*::\s*(super|[a-z_]\w*(?=\s*::)))*\s*::\s*/g, '')
    .split(/[;{}]|,\s*\n/).map((piece) => piece.replace(/\s+/g, '').replaceAll(SPACE, ' ')).filter(Boolean);
}

const testsIn = (texts) => texts.reduce((sum, text) => sum + (text.match(/^\s*#\[(tokio::)?test(\(.*\))?\]/gm)?.length ?? 0), 0);

/** Both piles against each other. In `rest` a piece has a number below zero when it is only before, and above zero when it is only after. */
export function compare(before, after) {
  const old = before.flatMap(pieces);
  const count = new Map();
  for (const piece of old) count.set(piece, (count.get(piece) ?? 0) - 1);
  for (const piece of after.flatMap(pieces)) count.set(piece, (count.get(piece) ?? 0) + 1);
  const rest = [...count].filter(([, number]) => number !== 0);
  const sum = (sign) => rest.reduce((all, [, number]) => all + Math.max(0, sign * number), 0);
  return { all: old.length, onlyBefore: sum(-1), onlyAfter: sum(1), testsBefore: testsIn(before), testsAfter: testsIn(after), rest };
}

const filesOf = (commit) => new Map(git('ls-tree', '-r', commit, '--', 'crates').split('\n').filter((line) => line.endsWith('.rs')).map((line) => {
  const [head, file] = line.split('\t');
  return [file, head.split(' ')[2]];
}));

function textsOf(blobs) {
  if (blobs.length === 0) return [];
  const out = execFileSync('git', ['cat-file', '--batch'], { input: `${blobs.join('\n')}\n`, maxBuffer: 1 << 30 });
  const texts = [];
  for (let at = 0; at < out.length;) {
    const end = out.indexOf(10, at);
    const size = Number(out.subarray(at, end).toString().split(' ')[2]);
    texts.push(out.subarray(end + 1, end + 1 + size).toString('utf8'));
    at = end + size + 2;
  }
  return texts;
}

/** The comparison of one commit with the one before it. */
export function moved(commit) {
  const [before, after] = [filesOf(`${commit}~1`), filesOf(commit)];
  const changed = (one, other) => [...one].filter(([file, blob]) => other.get(file) !== blob).map(([, blob]) => blob);
  return compare(textsOf(changed(before, after)), textsOf(changed(after, before)));
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  const commits = process.argv.slice(2).filter((word) => !word.startsWith('--'));
  if (commits.length === 0) {
    console.error('port-moved: name a commit');
    process.exitCode = 1;
  }
  for (const commit of commits) {
    const { all, onlyBefore, onlyAfter, testsBefore, testsAfter, rest } = moved(commit);
    console.log(git('log', '-1', '--format=%h %s', commit).trim());
    console.log(`  ${all} pieces, ${onlyBefore} only before, ${onlyAfter} only after, tests ${testsBefore} -> ${testsAfter}`);
    if (process.argv.includes('--show')) for (const [piece, number] of rest) console.log(`  ${number > 0 ? '+' : ''}${number} ${piece.slice(0, 160)}`);
  }
}
