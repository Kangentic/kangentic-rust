// Installs the Linux packages of a job. `main` keeps the files for each kind of computer, so a pull request fetches none.
//
// Where they have to be fetched, the first server is the one next to the computer. It has been so slow that nothing came within two
// minutes, and asking it again changed nothing. So the next try leaves it out, and the servers of Ubuntu follow.
//
// Kept files need no server. But apt also has the lists that came with the computer, and with a list of mirrors it asks a server for
// each file whose version is in them, though the same file was given to it. One job stood there for 32 minutes. So it gets no list, and then
// knows only what is installed and what it was given. That step can reach no server either, so nothing is left there to wait for. It once
// had a limit of 90 seconds all the same. On a computer with a busy disk that cut dpkg off between two packages, and no later try could mend it.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const SECONDS = [60, 120, 240];
/** Unpacking all of them takes 40 to 60 seconds, and more beside something that writes a lot. This is only for one that stands still. */
const KEPT_SECONDS = 480;
/** Nobody answers there, so apt fails at once in place of waiting. Its own `--no-download` also refuses the files given by their place. */
const NO_SERVER = ['-o', 'Acquire::http::Proxy=http://127.0.0.1:9', '-o', 'Acquire::https::Proxy=http://127.0.0.1:9', '-o', 'Acquire::Retries=0'];
/** An empty folder in place of the lists, and none of what apt made of the old ones. */
const noLists = (folder) => ['-o', `Dir::State::Lists=${folder}`, '-o', 'Dir::Cache::pkgcache=', '-o', 'Dir::Cache::srcpkgcache='];
/** The computer is thrown away after the job, so no file has to reach the disk before the next one is written. */
const FAST = ['-o', 'Dpkg::Options::=--force-unsafe-io'];
const FROM_KEPT = ['-y', '-q', '--no-install-recommends', ...FAST, ...NO_SERVER];
const QUIET = ['-y', '-qq', '--no-install-recommends', ...FAST];
const FETCHED = '/var/cache/apt/archives';
const SERVERS = '/etc/apt/apt-mirrors.txt';

const shown = (words) => spawnSync('sudo', words, { stdio: 'inherit' }).status;

/** apt does nothing before what was cut off between two packages is finished. */
const finishInstalls = (run) => run(['dpkg', '--configure', '-a']);
/** Each install else ends with an index of all manuals, which takes six seconds. */
const leaveOutManuals = (run) => run(['rm', '-f', '/var/lib/man-db/auto-update']);

const debsIn = (folder) => (fs.existsSync(folder) ? fs.readdirSync(folder) : []).filter((name) => name.endsWith('.deb')).map((name) => path.posix.join(folder, name));

function fetchWith(words, run) {
  for (const seconds of SECONDS) {
    if (run(['timeout', '-k', '5', String(seconds), 'apt-get', ...words]) === 0) return;
    console.log(`apt-get ${words[0]} failed or took over ${seconds} seconds. The server next to this computer is left out from here on`);
    run(['sed', '-i', '/azure/d', SERVERS]);
  }
  throw new Error(`apt-get ${words[0]} failed ${SECONDS.length} times`);
}

function fetchAll(packages, run) {
  fetchWith(['update', '-qq'], run);
  fetchWith(['install', ...QUIET, '--download-only', ...packages], run);
}

/** Takes the files in `folder` when they are there, and else fetches them. */
export function installPackages(packages, folder, run = shown) {
  // By their place, so apt asks no server for them.
  const kept = debsIn(folder).map((file) => (file.startsWith('/') ? file : `./${file}`));
  leaveOutManuals(run);
  if (kept.length > 0) {
    const empty = path.join(folder, 'no-lists');
    fs.mkdirSync(empty, { recursive: true });
    if (run(['timeout', '-k', '5', String(KEPT_SECONDS), 'apt-get', 'install', ...FROM_KEPT, ...noLists(empty), ...kept]) === 0) return `${kept.length} from the cache`;
    console.log(`The kept files could not be installed, or not within ${KEPT_SECONDS} seconds. So all are fetched`);
    finishInstalls(run);
  }
  fetchAll(packages, run);
  if (run(['apt-get', 'install', ...QUIET, ...packages]) !== 0) throw new Error('The packages could not be installed');
  return 'fetched';
}

/** Puts the files into `folder` for the cache, with all that the packages need and this computer does not have. */
export function keepPackages(packages, folder, run = shown, fetched = FETCHED) {
  fetchAll(packages, run);
  const files = debsIn(fetched);
  if (files.length === 0) throw new Error(`No package lies in ${fetched}, so an empty cache would be saved`);
  fs.mkdirSync(folder, { recursive: true });
  for (const file of files) fs.copyFileSync(file, path.join(folder, path.basename(file)));
  return files.length;
}
