// The commits of the old history, made anew on the copy, so that the work can be seen one by one. Each keeps its title, author,
// dates and the line about Claude, and its changes to files the copy does not have. Everything else is left to the commits that
// scripts/public-start.mjs puts on top.
//
// A list outside the repo says what is held back:
//
//   { "frozen": ["a regular expression of a path"], "hidden": ["<from>..<to>", "<commit>"],
//     "mustHide": ["<title>"], "titles": { "<old>": "<new>" } }
//
// A frozen file has its last version in every commit, from the first one it is in. A hidden commit is left out, and freezes each file
// it changes. So does every path that a frozen file had before. `mustHide` has titles of commits that `hidden` may not miss: their
// hashes change with each rebase, so `hidden` is filled in late, and a card is easily forgotten.

/** New rules and skills come at the end, in one piece. */
const LATER = /^\.claude\//;
const LICENSE_LINE = /^[+-]license(?:\.workspace)? = /;
const LINE_ABOUT_CLAUDE = /^Co-Authored-By: Claude\b.*<noreply@anthropic\.com>$/gim;

/** `raw` is the output of `git log --raw -z` with a commit's own fields between \x01 and \x02. */
export function readLog(raw) {
  return raw.split('\x01').slice(1).map((part) => {
    const end = part.indexOf('\x02');
    const [hash, author, committer, title, body] = part.slice(0, end).split('\x1f');
    const changes = [];
    const words = part.slice(end + 1).split('\0');
    for (let index = 0; index < words.length; index += 1) {
      const about = /^\n*:\d+ (\d+) [0-9a-f]+ ([0-9a-f]+) ([A-Z])/.exec(words[index]);
      if (about === null) continue;
      index += 1;
      changes.push({ mode: about[1], hash: about[2], kind: about[3], file: words[index] });
    }
    return { hash, author, committer, title, body, changes };
  });
}

/** The files a patch changes in more than the line that names the license. */
export function filesChanged(patch) {
  const files = new Set();
  let names = [];
  for (const line of patch.split('\n')) {
    if (line.startsWith('diff --git ')) names = [];
    else if (/^(?:---|\+\+\+) "?[ab]\//.test(line) && names.length < 2) names.push(line.replace(/^(?:---|\+\+\+) "?[ab]\//, '').replace(/"?\t?$/, ''));
    else if (/^[+-]/.test(line) && line !== '--- /dev/null' && line !== '+++ /dev/null' && !LICENSE_LINE.test(line)) for (const name of names) files.add(name);
    else if (/^Binary files /.test(line)) for (const [, name] of line.matchAll(/ "?[ab]\/(.*?)"?(?= and | differ$)/g)) files.add(name);
  }
  return files;
}

/** All of `paths`, and what they were called before. `renames` has [old, new] pairs. */
export function withOldNames(paths, renames) {
  const before = new Map();
  for (const [old, now] of renames) before.set(now, [...(before.get(now) ?? []), old]);
  const all = new Set(paths);
  for (const file of all) for (const old of before.get(file) ?? []) all.add(old);
  return all;
}

/**
 * What `git fast-import` reads. `older` has the files of the copy, `last` each file at the end with its mode and hash, and `first`
 * what the first commit takes along.
 */
export function streamOf(commits, { copy, ref, notes, older, last, first, isFrozen, isHidden, titles }) {
  const now = new Map();
  const parts = [];
  for (const { hash, author, committer, title, body, changes } of commits) {
    if (isHidden(hash)) continue;
    const lines = [];
    const set = (file, about) => {
      if (now.get(file) === about) return;
      now.set(file, about);
      lines.push(`M ${about} ${file}`);
    };
    for (const { mode, hash: blob, kind, file } of changes) {
      if (older.has(file) || file.startsWith(`${notes}/`) || LATER.test(file)) continue;
      if (isFrozen(file)) {
        if (kind !== 'D' && last.has(file)) set(file, last.get(file));
      } else if (kind !== 'D') set(file, `${mode} ${blob}`);
      else if (now.delete(file)) lines.push(`D ${file}`);
    }
    if (lines.length === 0) continue;
    const isFirst = parts.length === 0;
    if (isFirst) for (const [file, about] of first) lines.unshift(`M ${about} ${file}`);
    const text = [titles[title] ?? title, ...[body.match(LINE_ABOUT_CLAUDE)?.join('\n')].filter(Boolean)].join('\n\n') + '\n';
    parts.push(`commit ${ref}\nauthor ${author}\ncommitter ${committer}\ndata ${Buffer.byteLength(text)}\n${text}${isFirst ? `from ${copy}\n` : ''}${lines.join('\n')}\n\n`);
  }
  return { stream: parts.join(''), count: parts.length };
}

/** Makes the commits in the repository that `run` works in, and answers with the last one. */
export function makeHistory(run, { copy, source, notes, older, last, first, list }) {
  const ref = 'refs/public/history';
  const range = `${copy}..${source}`;
  if (run(['rev-list', '--merges', '--count', range]).trim() !== '0') throw new Error('the old history has a merge in it, and only one line of commits can be made anew');
  // An empty list would show the commits that have to stay hidden, and no scan can see that.
  if (list.hidden.length === 0 || list.frozen.length === 0) throw new Error('the list hides no commit or freezes no file, so it is not filled in. Do that, or say --without-history');
  const hidden = new Set(list.hidden.flatMap((commits) => run(commits.includes('..') ? ['rev-list', commits] : ['rev-parse', '--verify', `${commits}^{commit}`]).split('\n').filter(Boolean)));
  const isOurs = new Set(run(['rev-list', range]).split('\n').filter(Boolean));
  const strange = [...hidden].filter((commit) => !isOurs.has(commit));
  if (strange.length > 0) throw new Error(`the list hides a commit that is not in the history: ${strange[0].slice(0, 10)}`);

  const commits = readLog(run(['log', '--reverse', '--topo-order', '--raw', '--no-renames', '--abbrev=40', '-z', '--date=raw', '--format=%x01%H%x1f%an <%ae> %ad%x1f%cn <%ce> %cd%x1f%s%x1f%b%x02', range]));
  for (const title of list.mustHide) {
    const named = commits.filter((commit) => commit.title === title);
    if (named.length === 0) throw new Error(`no commit has the title "${title}", which the list wants hidden`);
    const open = named.find(({ hash }) => !hidden.has(hash));
    if (open) throw new Error(`${open.hash.slice(0, 10)} "${title}" has to be hidden, and the list does not hide it`);
  }
  const strangeTitle = Object.keys(list.titles).find((title) => !commits.some((commit) => commit.title === title));
  if (strangeTitle !== undefined) throw new Error(`no commit has the title "${strangeTitle}", for which the list has a better one`);
  const patterns = list.frozen.map((pattern) => new RegExp(pattern));
  const files = [...new Set([...commits.flatMap(({ changes }) => changes.map(({ file }) => file)), ...last.keys()])];
  const idle = patterns.find((pattern) => !files.some((file) => pattern.test(file)));
  if (idle) throw new Error(`no file was ever called ${idle}, which the list freezes`);
  const named = files.filter((file) => patterns.some((pattern) => pattern.test(file)));
  // The names in it have to look the same whatever the user's own settings say, or no file is found and none is frozen.
  const mended = [...hidden].flatMap((commit) => [...filesChanged(run(['-c', 'diff.noprefix=false', '-c', 'diff.mnemonicPrefix=false', 'show', '--format=', '-U0', '--no-renames', '--no-color', '--no-ext-diff', '--no-textconv', '--src-prefix=a/', '--dst-prefix=b/', commit]))]);
  const moves = run(['log', '--raw', '-M', '-l0', '--diff-filter=R', '-z', '--format=', range]).split('\0');
  const renames = moves.flatMap((word, index) => (/^\n*:.* R\d+$/.test(word) ? [[moves[index + 1], moves[index + 2]]] : []));
  const frozen = withOldNames([...named, ...mended], renames);

  const { stream, count } = streamOf(commits, { copy, ref, notes, older, last, first, isFrozen: (file) => frozen.has(file), isHidden: (commit) => hidden.has(commit), titles: list.titles });
  if (count === 0) throw new Error('no commit is left');
  run(['update-ref', '-d', ref]);
  run(['fast-import', '--quiet', '--force', '--date-format=raw'], { input: stream });
  const tip = run(['rev-parse', ref]).trim();
  run(['update-ref', '-d', ref]);
  return { tip, count, frozen };
}

/** What in the commits shows more of a frozen file than its last version. */
export function shownOfFrozen(run, { copy, tip, frozen, last }) {
  const commits = readLog(run(['log', '--raw', '--no-renames', '--abbrev=40', '-z', '--format=%x01%H%x1f%x1f%x1f%s%x1f%x02', `${copy}..${tip}`]));
  return commits.flatMap(({ hash, changes }) => changes.filter((change) => frozen.has(change.file) && last.get(change.file) !== `${change.mode} ${change.hash}`).map(({ file }) => `${hash.slice(0, 10)} ${file}`));
}
