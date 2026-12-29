// Reads what a commit or a push would show to everybody: the texts of the commits, the lines they add and the names of the
// files. It stops what must not be public. A finding names the place and the kind, and never prints what it found.
//
//   node scripts/public-scan.mjs --staged --message <file>   what the next commit would hold
//   node scripts/public-scan.mjs <from>..<to>                the commits of a range
//   node scripts/public-scan.mjs --push                      what a push of main to origin would send, and whether it may go there
//   node scripts/public-scan.mjs --pre-push <remote> <address>   the same for .husky/pre-push, which hands in the refs
//
// It ends with 0 when nothing stops, 1 when something does, and 2 when it could not look.
//
// The names of other projects, and the sentences that tell of a weak spot, are in no file of this repo, because a list of
// them would publish them. They stand in a file outside it (LIST), or where `git config kangentic.publicScanList` says:
//   { "names": ["Some-Project"], "weakSpots": ["a regular expression"] }
// Without that file it could not look, in a checkout that still has the old history. Any other checkout has none of those names
// to give away, so there it looks for all the rest and says so.
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { pathToFileURL } from 'node:url';

/** The last commit that the desktop repo has too. All of it is public. */
export const COPY = 'ce556826c5b18db34fb0f5e507440814ce73cd76';
/** The first commit after it in the history that was never cleaned. What contains it goes only where it is already. */
export const FIRST_UNCLEANED = '772d1aa6f5866e9f49f31599a4d563016664b6d5';
export const LIST = path.join(os.homedir(), '.config', 'kangentic-rust', 'public-scan.json');

/** Names that stand for anybody in a home folder. */
const STAND_INS = new Set(['dev', 'developer', 'user', 'username', 'users', 'name', 'you', 'me', 'someone', 'somebody', 'test', 'tester', 'runner', 'runneradmin', 'builder', 'public', 'default', 'shared', 'linuxbrew', 'root', 'ubuntu', 'node', 'alice', 'bob', 'example', 'x', 'u']);
/** Tests make up names of every shape, so there only the name of this computer's user counts. */
const MADE_UP = /(?:^|\/)(?:fixtures|tests|examples|record)\/|[._-]tests?\.\w+$/;
const HOME_FOLDER = /(?:[\\/]+Users|[A-Za-z]:[\\/]+users|(?<![\w.~}\])-])\/(?:home|c\/users))[\\/]+([\p{L}\p{N}_][\p{L}\p{N}_.-]*)/gu;
/** The same folder as an agent writes it into the name of a folder of its own. */
const DASHED_HOME = /(?<![\w-])(?:[A-Za-z]-)?-Users-([\p{L}\p{N}_]+)/gu;
const ADDRESS = /(?:(?<![\w.+/@\\:-])|(?<=mailto:)|(?<=\\[nrt]))(?!git@)[a-z0-9][\w.+-]*@((?:[a-z0-9-]+\.)+[a-z]{2,})(?![\w-])/giu;
/** Domains nobody can own, and addresses that belong to a service. */
const NO_PERSON = /(?:^|\.)(?:example|test|invalid|localhost|local|internal|lan)$|(?:^|\.)example\.[a-z.]+$|^[a-z]\.[a-z]+$|(?:^|\.)visualstudio\.com$|^users\.noreply\.github\.com$|^(?:github|gitlab|bitbucket|anthropic|kangentic)\.(?:com|org)$|^(?:ssh\.)?dev\.azure\.com$|\.(?:png|jpe?g|gif|svg|webp|ico|icns)$/i;
const KEYS = [
  /\bgh[pousr]_[A-Za-z0-9]{36}/, /\bgithub_pat_\w{60,}/, /\bglpat-[\w-]{20}/, /\bsk-(?:ant|proj|or)-[\w-]{24,}/, /\bAKIA[0-9A-Z]{16}\b/,
  /\bxox[abeoprs]-[\w-]{20,}/, /\bAIza[\w-]{35}\b/, /\blin_(?:api|oauth)_\w{32,}/, /\bnpm_[A-Za-z0-9]{36}\b/, /\bATATT3x[\w=-]{40,}/, /\bcio[A-Za-z0-9]{32}\b/,
  /\beyJ[\w-]{16,}\.eyJ[\w-]{16,}\.[\w-]{24,}/, /-----BEGIN [A-Z ]*PRIVATE KEY-----(?:\\r|\\n|\s)*[A-Za-z0-9+/=]{60}/,
];
/** A key in a file of its own, which has it on the lines below its head. */
const KEY_HEAD = /-----BEGIN [A-Z ]*PRIVATE KEY-----/;
const KEY_LINE = /^[\s"'`]*[A-Za-z0-9+/=]{60}/;
const NAMED_KEY = /(?:api[_-]?key|secret|token|passw(?:or)?d|passphrase)["']?\s*[:=]\s*["']([\w+/=-]{24,})["']/gi;
/** Nobody was ever given a key with such a run in it. */
const IN_ORDER = /0123456789|123456789[0a]|abcdefgh|A{16}|x{8}/i;
const FOLDER = 'port';
const NOTES = new RegExp(`(?<![\\w-])(?<!refs/)${FOLDER}/(?:results|tasks|trials|e2e|inventory|public|[\\w-]+\\.(?:md|json))\\b|['"]${FOLDER}['"], ?['"](?:results|tasks|trials|e2e|inventory)`);
const OWNER = /\bthe owner\b/i;
const WEAK_SPOT = /\b(?:vulnerabilit(?:y|ies)|exploit(?:s|ed|able)?|security (?:hole|flaw|bug)s?|weak spots?|attackers? (?:can|could|may))\b/i;

/** Places where one kind is right, each with its reason. */
const FINE = [
  { kind: 'address', file: /(?:^|\/)(?:(?:LICENSE|NOTICE|COPYING)(?:[.-][\w.-]+)?|THIRD_PARTY_NOTICES|notices\/[^/]+)$/i, why: 'license texts name their authors' },
];

/** What only gets a word until the clean start is made (scripts/public-start.mjs), because that leaves these out. */
const LATER = new Set(['owner', 'notes']);
const SAYS = {
  home: 'a home folder',
  address: 'an email address',
  key: 'what looks like a key or a token',
  name: 'the name of another project',
  owner: '"the owner". Give the reason itself',
  notes: 'a path in the private notes',
  notesFile: 'a file of the private notes',
  weakSpot: 'words that tell of a weak spot',
};

/** How evenly a text uses its characters, in bits. Words stay below 3.5 and random text of this length is above it. */
function randomness(text) {
  const counts = new Map();
  for (const character of text) counts.set(character, (counts.get(character) ?? 0) + 1);
  return [...counts.values()].reduce((sum, count) => sum - (count / text.length) * Math.log2(count / text.length), 0);
}

/** Finds the kinds in one line. `list` is the file outside the repo, `userName` whose computer this is. */
export function makeReader({ names, weakSpots }, userName = '') {
  const escaped = names.map((name) => name.replace(/[.*+?^${}()|[\]\\]/g, '\\$&').replace(/[-_ ]/g, '[-_ ]?'));
  const named = escaped.length > 0 ? new RegExp(`(?<![A-Za-z0-9])(?:${escaped.join('|')})(?![A-Za-z0-9])`, 'i') : null;
  const told = weakSpots.map((words) => new RegExp(words, 'i'));
  const isPerson = (found, file) => {
    const name = found.replace(/[.-]+$/, '');
    return name.toLowerCase() === userName.toLowerCase()
      || (!STAND_INS.has(name.toLowerCase()) && !(file !== undefined && MADE_UP.test(file)));
  };
  return (line, { file } = {}) => {
    const isText = file === undefined;
    const kinds = [];
    if ([...line.matchAll(HOME_FOLDER), ...line.matchAll(DASHED_HOME)].some(([, name]) => isPerson(name, file))) kinds.push('home');
    if ([...line.matchAll(ADDRESS)].some(([, domain]) => !NO_PERSON.test(domain))) kinds.push('address');
    if (KEYS.some((shape) => shape.test(line) && !IN_ORDER.test(shape.exec(line)[0])) || [...line.matchAll(NAMED_KEY)].some(([, value]) => /\d/.test(value) && /[a-z]/i.test(value) && !IN_ORDER.test(value) && randomness(value) > 4)) kinds.push('key');
    if (named?.test(line)) kinds.push('name');
    if (NOTES.test(line)) kinds.push('notes');
    if (isText && OWNER.test(line)) kinds.push('owner');
    if (told.some((words) => words.test(line)) || (isText && WEAK_SPOT.test(line))) kinds.push('weakSpot');
    return kinds.filter((kind) => !FINE.some((place) => place.kind === kind && !isText && place.file.test(file)));
  };
}

/**
 * Reads the output of `git log -p` line by line, with the format of `LOG`. `found` gets `{ commit, file, line, kind }`, and
 * `file` is undefined for the text of a commit. Line 0 is the name of a file, or the people of a commit.
 */
export function makeLogReader(read, { isBefore, found }) {
  let commit = '';
  let file;
  let nameAbove = '';
  let line = 0;
  let isText = false;
  /** How many lines the hunk still adds and takes. A line that looks like a header is content as long as one is left. */
  let left = { added: 0, taken: 0 };
  /** In how many more lines the key below a head may begin. An encrypted one has three lines between. */
  let linesToKey = 0;
  const isLeftOut = () => isBefore && file?.startsWith(`${FOLDER}/`);
  const kindsOf = (text) => {
    const kinds = read(text, file === undefined ? {} : { file });
    linesToKey -= 1;
    if (KEY_HEAD.test(text)) linesToKey = 5;
    else if (linesToKey > 0 && KEY_LINE.test(text) && !IN_ORDER.test(text)) {
      linesToKey = 0;
      if (!kinds.includes('key')) kinds.push('key');
    }
    return kinds;
  };
  const takeName = (name) => {
    if (name === file) return;
    file = name;
    if (isLeftOut()) return;
    if (file.startsWith(`${FOLDER}/`)) found({ commit, file, line: 0, kind: 'notesFile' });
    for (const kind of read(file, { file })) if (kind !== 'notes') found({ commit, file, line: 0, kind });
  };
  return (text) => {
    if (text.startsWith('\u0001')) {
      const [hash, people = ''] = text.slice(1).split('\u001f');
      commit = hash;
      [file, line, isText, linesToKey] = [undefined, 0, true, 0];
      // An address belongs to every commit, so only a name of the list counts here.
      if (read(people).includes('name')) found({ commit, line: 0, kind: 'name' });
      return;
    }
    if (isText) {
      if (text === '\u0002') isText = false;
      else {
        line += 1;
        for (const kind of kindsOf(text)) found({ commit, line, kind });
      }
      return;
    }
    if (left.added > 0 && text.startsWith('+')) {
      if (!isLeftOut()) for (const kind of kindsOf(text.slice(1))) found({ commit, file, line, kind });
      left.added -= 1;
      line += 1;
      return;
    }
    if (left.taken > 0 && text.startsWith('-')) {
      left.taken -= 1;
      return;
    }
    const hunk = /^@@ -\d+(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/.exec(text);
    if (hunk) {
      left = { taken: Number(hunk[1] ?? 1), added: Number(hunk[3] ?? 1) };
      line = Number(hunk[2]);
      linesToKey = 0;
      return;
    }
    const both = /^diff --git "?a\/(.*?)"? "?b\/\1"?$/.exec(text)?.[1];
    if (both !== undefined) nameAbove = both;
    // A picture and an empty file have no line with their name but the first.
    else if (text.startsWith('new file mode ')) takeName(nameAbove);
    const name = /^\+\+\+ "?b\/(.*?)"?\t?$/.exec(text)?.[1];
    if (name !== undefined) takeName(name);
  };
}

/** Whether a push of `tip` may go to a remote whose `main` is `there`, or undefined when it has none. */
export function mayGoThere({ tip, there, contains }) {
  return !contains(tip, FIRST_UNCLEANED) || (there !== undefined && contains(there, FIRST_UNCLEANED));
}

const DIFF = ['-c', 'core.quotepath=false', '-c', 'diff.noprefix=false', '-c', 'diff.mnemonicPrefix=false'];
// A file that moved is read whole: what it was called before may be a place nobody looked at.
const SHOWN = ['-p', '-U0', '--no-renames', '--no-color', '--no-ext-diff', '--no-textconv'];
const LOG = '--format=%x01%H%x1f%an %ae %cn %ce%n%B%n%x02';

function main(options) {
  const git = (...rest) => execFileSync('git', rest, { encoding: 'utf8', maxBuffer: 1 << 30, stdio: ['ignore', 'pipe', 'ignore'] }).trim();
  const answer = (...rest) => {
    try {
      return git(...rest);
    } catch {
      return undefined;
    }
  };
  const contains = (tip, commit) => answer('merge-base', '--is-ancestor', commit, tip) !== undefined;
  const stop = (text) => {
    console.error(`public-scan: ${text}`);
    process.exitCode = 2;
  };

  const place = answer('config', 'kangentic.publicScanList') || LIST;
  const readWith = (list) => makeReader(list, os.userInfo().username);
  let read;
  try {
    const list = JSON.parse(fs.readFileSync(place, 'utf8'));
    if (!Array.isArray(list.names) || !Array.isArray(list.weakSpots)) throw new Error('it needs "names" and "weakSpots"');
    read = readWith(list);
  } catch (error) {
    if (error.code === 'ENOENT' && answer('cat-file', '-e', FIRST_UNCLEANED) === undefined) {
      console.log('public-scan: there is no list of names here, so it looks for everything else');
      read = readWith({ names: [], weakSpots: [] });
      // The error of a parser quotes what it read.
    } else return stop(`the list of names outside the repo cannot be read (${error.code ?? (error instanceof SyntaxError ? 'it is no JSON, or a weak spot in it is no regular expression' : error.message)}). The top of scripts/public-scan.mjs says where it is and what it holds`);
  }

  const findings = [];
  const scan = async (command, isBefore, onStart = () => {}) => {
    const reader = makeLogReader(read, { isBefore, found: (one) => findings.push({ ...one, isBefore }) });
    onStart(reader);
    const child = spawn('git', command, { stdio: ['ignore', 'pipe', 'inherit'] });
    const ended = new Promise((resolve) => child.on('close', resolve));
    // By the line feed alone. A carriage return in the middle of a line, as a terminal writes it, ends none.
    child.stdout.setEncoding('utf8');
    let rest = '';
    for await (const part of child.stdout) {
      const lines = (rest + part).split('\n');
      rest = lines.pop();
      for (const line of lines) reader(line.replace(/\r$/, ''));
    }
    if (rest !== '') reader(rest);
    if (await ended !== 0) throw new Error(`git ${command.find((word) => !word.startsWith('-') && !word.includes('='))} failed`);
  };
  const scanRange = async (range) => {
    const tip = range.split('..').at(-1) || 'HEAD';
    const before = findings.length;
    await scan([...DIFF, 'log', '--reverse', '--diff-merges=first-parent', ...SHOWN, LOG, range, '--'], contains(tip, FIRST_UNCLEANED));
    // An old version of a file may name one of the notes, which leads nowhere. The last one may not.
    const named = new Set(findings.slice(before).filter((one) => one.kind === 'notes' && one.file !== undefined).map((one) => one.file));
    for (const file of named) {
      // Git writes a name with such a character in another way, so it cannot be asked for.
      if (file.includes('\\')) continue;
      const isThere = answer('cat-file', '-e', `${tip}:${file}`) !== undefined;
      if (!isThere || !git('show', `${tip}:${file}`).split('\n').some((line) => read(line, { file }).includes('notes'))) named.delete(file);
    }
    findings.push(...findings.splice(before).filter((one) => one.kind !== 'notes' || one.file === undefined || named.has(one.file)));
  };

  /** `address` is where the push goes, which can be another place than the one a fetch from `remote` asks. */
  const scanPush = async ({ tip, remote, address, branch, to }) => {
    const listed = answer('ls-remote', address, 'refs/heads/main');
    if (listed === undefined) throw new Error(`${remote} does not answer`);
    const there = listed.split(/\s/)[0] || undefined;
    if (!mayGoThere({ tip, there, contains })) {
      console.error(`public-scan: REFUSED. ${branch} has the history that was never cleaned, and ${remote} does not have that yet. Push nothing there`);
      process.exitCode = 1;
      return;
    }
    // The archive of the old history takes it as it was, private things included. It has that history, or this line is not reached.
    if (to.startsWith('refs/archive/') && contains(tip, FIRST_UNCLEANED)) return;
    const text = answer('cat-file', '-t', tip) === 'tag' ? git('cat-file', 'tag', tip).split('\n\n').slice(1).join('\n\n') : '';
    const kinds = new Set([...read(text), ...read(to).filter((kind) => kind === 'name')]);
    for (const kind of kinds) findings.push({ commit: tip, line: 0, kind, isRef: true, isBefore: contains(tip, FIRST_UNCLEANED) });
    // What the remote has already does not go up again, also for a branch that left main a while ago.
    await scanRange(`${(there && answer('merge-base', there, tip)) || COPY}..${tip}`);
  };

  const run = async () => {
    if (options[0] === '--staged') {
      const message = options[1] === '--message' ? options[2] : undefined;
      await scan([...DIFF, 'diff', '--cached', ...SHOWN], contains('HEAD', FIRST_UNCLEANED), (reader) => {
        reader('\u0001');
        if (message !== undefined) for (const line of fs.readFileSync(message, 'utf8').split(/\r?\n/)) reader(line);
        reader('\u0002');
      });
    } else if (options[0] === '--push') await scanPush({ tip: git('rev-parse', 'refs/heads/main'), remote: 'origin', address: git('remote', 'get-url', '--push', 'origin'), branch: 'main', to: 'refs/heads/main' });
    else if (options[0] === '--pre-push') {
      for (const line of fs.readFileSync(0, 'utf8').split('\n').filter(Boolean)) {
        const [from, tip, to] = line.split(' ');
        if (!/^0+$/.test(tip)) await scanPush({ tip, remote: options[1], address: options[2] ?? options[1], branch: from, to });
      }
    } else if (options.length === 1 && options[0].includes('..')) await scanRange(options[0]);
    else throw new Error('say what to read. The top of scripts/public-scan.mjs has the ways');
  };

  return run().then(() => {
    const stops = findings.filter((one) => !one.isBefore || !LATER.has(one.kind));
    // The name of a file can be the finding itself.
    const isPrivate = (words) => read(words, { file: words }).some((kind) => kind !== 'notes');
    const shown = (file) => {
      if (!isPrivate(file)) return file;
      const masked = file.split('/').map((part) => (isPrivate(part) ? '***' : part)).join('/');
      return isPrivate(masked) ? '***' : masked;
    };
    const about = (one) => {
      if (one.file !== undefined) return `${shown(one.file)}${one.line > 0 ? `:${one.line}` : ', its name'}`;
      if (one.isRef) return 'the name of the branch or tag, or the text of the tag';
      return one.line > 0 ? `text, line ${one.line}` : 'author or committer';
    };
    const at = (one) => [one.commit.slice(0, 10), about(one)].filter(Boolean).join(' ');
    for (const one of findings) console.log(`${stops.includes(one) ? 'STOP' : 'later'}  ${at(one)}  ${SAYS[one.kind]}`);
    const later = findings.length - stops.length;
    if (later > 0) console.log(`public-scan: ${later} of these stop nothing today. The clean start leaves them out, and new texts do without them`);
    if (stops.length > 0) process.exitCode = 1;
    console.log(`Public scan: ${process.exitCode ? 'failed' : 'passed'}`);
  }).catch((error) => stop(error.message));
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) await main(process.argv.slice(2));
