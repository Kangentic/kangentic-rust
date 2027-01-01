// Runs what starts agents or ends processes in a Linux container, where the port sees only its own processes.
//
//   node scripts/port-box.mjs test [crate]     compiles the workspace, or one crate, on Linux and runs its tests
//   node scripts/port-box.mjs ignored [crate]  the same for the tests with #[ignore], which never run outside of it
//   node scripts/port-box.mjs ignored <1/2>    the first of two parts of all of those, for a job of GitHub
//       [--oldest-git] [--newest-git]         with the oldest Git the app takes, or the newest. Else with the one of Ubuntu
//   node scripts/port-box.mjs lines [crate]    which lines all of those tests run together, for scripts/port-lines.mjs
//   node scripts/port-box.mjs mutants <crate> [files]
//                                             breaks the code in one place after the other, and names each break that no
//                                             test notices. Only in here, because broken code can end or remove anything
//                                             Of `app` and `core` it leaves out the tests in `running-agent`, and so does `lines`
//       [--shard=0/20]                        only each 20th break, spread over all files: a sample of a large crate
//       [--re=<expression>]                   only the breaks whose name fits, as results.txt has it. More than one may be given
//   node scripts/port-box.mjs specs [groups or files] [--original]
//                                             plays end to end files of the original, against the port or the original
//       [--without-name] [--quick]            for a port that has not all joined. port-spec.mjs says what each does
//       [--devtools]                         with the tools for developers. `test` and `ignored` take it too
//       [--screens] [--webkit]                the files of the screens and not the end to end ones; in Playwright's WebKit
//       [--small]                             with the page of a package, which is another build than the quick one
//   node scripts/port-box.mjs proof <files>    whether end to end files in Rust can take the place of the old ones:
//                                             scripts/port-spec/same-tests.mjs. It leaves dist/port-box/proof.json
//   node scripts/port-box.mjs window [parts] [--rounds=3]
//                                             the real window. scripts/port-box/window.mjs has the parts
//   node scripts/port-box.mjs package          builds the deb and the rpm on Ubuntu 22.04, and puts them in dist/port-box/packages
//       [--built-screens]                     with the page that lies in this checkout already, as on a computer with ARM
//   node scripts/port-box.mjs install [deb|rpm|system]
//                                             installs each of those on plain systems, starts it, takes it away. The systems are
//                                             ubuntu-22.04, debian-12, ubuntu-24.04, almalinux-9 and fedora
//   node scripts/port-box.mjs refuse [deb|rpm] tries each of those on a system that is too old for it, which has to refuse it
//   node scripts/port-box.mjs moves [deb|rpm|system]
//                                             on the same systems, almalinux-9 left out: updates an installed app of Electron to those packages, as the old app does it by itself. The
//                                             old packages of scripts/port-old-app.mjs lie in dist/port-box/old. Then it
//                                             updates the packages in dist/port-box/before, of an earlier version of this app. A phone
//                                             connects by the program in dist/port-box/phone
//   node scripts/port-box.mjs bench [8,20,40]  counts how many busy agents the original and the port carry
//       [--rounds=3]                          climbs of each, in turns: the middle and the spread
//       [--profile]                           the port alone, and in which functions its page spends the time
//   node scripts/port-box.mjs tools [checks]   asks the port and the original the same and compares the answers:
//                                             scripts/port-tools-compare.mjs, which lists the checks
//   node scripts/port-box.mjs shell            a shell in the container, to look around
//   node scripts/port-box.mjs image <file>     takes the image from this file, or makes it and puts it there
//
// It plays the last commit of this checkout, so commit first. Two runs go side by side, each with a container and a
// volume of its own, and a third one waits. `bench` and the parts of `window` that measure run alone. A second run also
// waits while less than 16 GB of memory are free, and every run while less than 12 GB are left to promise. No run starts
// before one that measures and already waits, whichever checkout it is from.
//
// The container has no folder, network or process of this computer. Only the step that fetches packages has a
// network. What was found is in dist/port-box/results.txt. How it is made: scripts/port-box/docker.mjs and
// setup.sh. It cannot show what only Windows has: its terminals (ConPTY), its shells
// and how a window behaves there. For those `node scripts/port-spec.mjs --vm <folder>` writes a folder that a Windows machine plays. It
// plays the end to end files in TypeScript, and none in Rust.
//
// A computer of GitHub has less, so .github/workflows/rust-ci.yml sets these. Without them all is as above:
//   PORT_BOX_PROCESSORS, PORT_BOX_MEMORY  what the container may use, such as 4 and 12g
//   PORT_BOX_FREE       how many GB have to be free before a run starts, and 0 for a computer that has nothing else to do
//   PORT_BOX_JOBS       how many compilers run at once, where that is not three
//   PORT_BOX_WORK       /box/work, when that folder of the computer itself is the one of the container. On GitHub only
//   PORT_BOX_PAGES      a folder with the pages of `cargo run -p kangentic-app -- screens`, built elsewhere
//   PORT_BOX_PROGRAMS   a folder with the port's programs, built elsewhere with that page inside. `specs` then compiles nothing and
//                       fetches only what plays the files
//
// After every run, and every few minutes of one, it lets Docker's machine give its file cache back to Windows:
// scripts/port-box/machine.mjs.
import { execFileSync, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { BASE, INSTALL_BASES, NAME, PACKAGE_BASE, REFUSED_BASES, openDocker } from './port-box/docker.mjs';
import { OPTIMIZED_PARTS, WINDOW_PARTS } from './port-box/window.mjs';
import { openMachine } from './port-box/machine.mjs';
import { joinKept } from './port-lines.mjs';
import { annotate } from './port-ci/annotate.mjs';
import { WITH_TOOLS } from './port-ci/steps.mjs';
import { computerLine, meterLine, openMeter } from './port-ci/meter.mjs';
import { memoryGate } from './port-memory.mjs';
import { FROM_A_COPY } from './port-run-copy.mjs';
import { pageFor } from './port-spec.mjs';
import { archiveIn, readPin, toolsFolder } from './port-chromium.mjs';
import { namesFolder } from './port-symbols.mjs';
import { parseShardArgument } from './ui-shard-plan.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const GIGABYTE = 1024 ** 3;

const USAGE = 'port-box: use test [crate], ignored [crate or part such as 1/2], lines [crate], mutants <crate> [files] [--shard=0/20] [--re=<expression>], specs [groups or files] [--original] [--without-name] [--quick] [--small] [--screens] [--webkit], proof <files>, window [parts] [--rounds=3], package [--built-screens], install [deb|rpm|ubuntu-22.04|debian-12|ubuntu-24.04|almalinux-9|fedora], refuse [deb|rpm], moves [the same without almalinux-9], image <file>, bench [steps] [--rounds=3] [--profile], tools [checks] or shell. test, ignored, specs and proof take --devtools, and the first two --oldest-git or --newest-git';

/** The tools for developers of the app, which any other build has none of. */
const TOOLS = '--devtools';
/** Another Git than the one of Ubuntu. setup.sh has both. */
const GITS = ['--oldest-git', '--newest-git'];

/** Which breaks `mutants` makes. */
const isChoiceOfBreaks = (word) => /^--re=./.test(word) || (/^--shard=\d+\/\d+$/.test(word) && Number(word.slice(8).split('/')[0]) < Number(word.split('/')[1]));

/** Go on to port-spec.mjs as they are, and SCREENS chooses its files. */
const SPEC_SWITCHES = ['--original', '--without-name', '--quick', '--webkit', TOOLS];
const SCREENS = '--screens';

/** The page of a package lies in this checkout already, where `screens --small` puts it. */
const BUILT_SCREENS = '--built-screens';
/** One part of the tests with #[ignore], such as `1/2`. */
const isPart = (word) => /^\d+\/\d+$/.test(word);

export function readArguments([what, ...rest]) {
  const known = { specs: [...SPEC_SWITCHES, SCREENS, '--small'], test: [TOOLS, ...GITS], ignored: [TOOLS, ...GITS], proof: [TOOLS], bench: ['--profile'], package: [BUILT_SCREENS] }[what] ?? [];
  const switches = rest.filter((word) => known.includes(word) || ((what === 'bench' || what === 'window') && /^--rounds=[1-9]$/.test(word)) || (what === 'mutants' && isChoiceOfBreaks(word)));
  const words = rest.filter((word) => !switches.includes(word));
  const option = words.find((word) => word.startsWith('-'));
  if (option) throw new Error(`port-box: there is no option ${option}`);
  if ((what === 'ignored' || (what === 'test' && !words.some(isPart))) && words.length <= 1) {
    const [part] = words.filter(isPart);
    if (part) parseShardArgument(part);
    // Cargo takes the feature only when the crate that has it is among the chosen ones. A part is cut from all of them.
    if (switches.includes(TOOLS) && words.some((crate) => crate !== part && !WITH_TOOLS.includes(crate) && !WITH_TOOLS.includes(`kangentic-${crate}`))) {
      throw new Error(`port-box: ${TOOLS} is only for the crates that have those tools. Give ${WITH_TOOLS.join(' or ')}, or no crate`);
    }
    return { what, inside: [...words, ...switches] };
  }
  if (what === 'lines' && words.length <= 1) return { what, inside: words };
  if (what === 'mutants' && words.length > 0 && words.slice(1).every((word) => /^crates\/[\w./*-]+\.rs$/.test(word))) return { what, inside: [...words, ...switches] };
  if (what === 'specs') {
    const passedOn = switches.filter((word) => word !== '--small');
    const [isOriginal, hasScreens, isSmall] = ['--original', SCREENS, '--small'].map((word) => switches.includes(word));
    if (hasScreens && isSmall) throw new Error(`port-box: ${SCREENS} has a page of its own, and --small is for the other one`);
    return { what, inside: [...words, ...passedOn], isOriginal, hasScreens, isSmall };
  }
  if (what === 'proof' && words.length > 0) return { what, inside: [...words, ...switches] };
  if (what === 'window' && words.every((word) => WINDOW_PARTS.includes(word))) {
    return { what, inside: [...words, ...switches] };
  }
  if (what === 'tools') return { what, inside: words };
  if (what === 'bench' && words.length <= 1 && words.every((word) => /^\d+(,\d+)*$/.test(word))) return { what, inside: [...words, ...switches], profiles: switches.includes('--profile') };
  if (what === 'package' && words.length === 0 && switches.includes(BUILT_SCREENS)) return { what, inside: [], hasBuiltScreens: true };
  if ((what === 'shell' || what === 'package') && words.length === 0) return { what, inside: [] };
  if (what === 'image' && words.length === 1) return { what, inside: [], file: words[0] };
  if ((what === 'install' || what === 'moves') && words.length <= 1) {
    const offered = Object.keys(INSTALL_BASES).filter((system) => what === 'install' || !INSTALL_BASES[system].isInstallOnly);
    const systems = offered.filter((system) => words.every((word) => word === system || word === INSTALL_BASES[system].kind));
    if (systems.length > 0) return { what, inside: systems };
  }
  const kinds = Object.keys(REFUSED_BASES);
  if (what === 'refuse' && words.length <= 1 && words.every((word) => kinds.includes(word))) return { what, inside: words.length > 0 ? words : kinds };
  throw new Error(USAGE);
}

/**
 * Puts the commit into the checkout of the volume. Files that stay the same keep their times, so Cargo builds little. Without a bundle
 * the checkout has the commit already.
 */
export function takeSources(commit, hasBundle = true) {
  if (!/^[0-9a-f]{40}$/.test(commit)) throw new Error(`port-box: ${commit} is not a commit`);
  return [
    'set -e',
    'mkdir -p /box/work/source',
    'cd /box/work/source',
    // A run that was stopped inside a Git command leaves its lock. Only one container has this volume at a time.
    'if [ -d .git ]; then find .git -name "*.lock" -delete; fi',
    // Such a run also leaves its turn in port-spec. Its process number can belong to another program in this container.
    'rm -f dist/port-spec/running.txt',
    'git init --quiet',
    ...(hasBundle ? ['git fetch --quiet /box/in/source.bundle HEAD'] : []),
    `git checkout --quiet --force --detach ${commit}`,
    'git clean --quiet --force -d',
  ].join('\n');
}

/** A login shell, because the image keeps its settings in /etc/profile.d. */
export function insideCommand(words, before = 'cd /box/work/source') {
  const quoted = words.map((word) => `'${word.replaceAll("'", "'\\''")}'`).join(' ');
  return ['bash', '-lc', `${before}\nexec node scripts/port-box/inside.mjs ${quoted}`];
}

/** The image a run plays in: the system it is made from, the script that makes it, and its name, which changes with both. */
export function imageOf(what, read = (name) => fs.readFileSync(path.join(ROOT, 'scripts', 'port-box', name), 'utf8')) {
  const [base, script, prefix] = what === 'package' ? [PACKAGE_BASE, 'setup-package.sh', 'package-'] : [BASE, 'setup.sh', ''];
  // Without line ends, which Git may write another way in another checkout.
  const setup = read(script).replaceAll('\r\n', '\n');
  return { base, setup, image: `${NAME}:${prefix}${createHash('sha256').update(base).update(setup).digest('hex').slice(0, 12)}` };
}

/** What the step that fetches packages is told beside its name. */
const PACKAGES_FOR = { package: ['package'], ignored: ['tests-only'] };

/** What each container of a run is asked for. `files` are on this computer. Only the first two have a network. */
export function containers({ image, base = BASE, commit, wishes, files }) {
  const sources = files.bundle ? [[files.bundle, '/box/in/source.bundle']] : [];
  const checkout = takeSources(commit, sources.length > 0);
  const extra = files.programs ? ['played'] : PACKAGES_FOR[wishes.what] ?? [];
  return {
    setup: { image: base, isSetup: true, hasNetwork: true, command: ['bash', '/setup.sh'], takes: [[files.setup, '/setup.sh']], saveAs: image },
    packages: { image, hasNetwork: true, command: insideCommand(['packages', ...extra], checkout), takes: sources },
    // Both take the sources once more, because another run can have put its own there since the packages came.
    play: {
      image,
      command: insideCommand([wishes.what, ...wishes.inside], `${checkout}\ncp /box/in/results.txt /box/out/results.txt`),
      takes: [[files.head, '/box/in/results.txt'], ...sources, ...(files.programs ? [[files.programs, '/box/in/programs']] : []), ...(files.screens ? [[files.screens, '/box/in/screens'], [files.viewer, '/box/in/viewer']] : []), ...(files.pageNames ? [[files.pageNames, '/box/in/page-names.wasm']] : []), ...(files.chromium ? [[files.chromium, `/box/in/${path.basename(files.chromium)}`]] : []), ...(files.specPage ? [[files.specPage, '/box/in/spec-page']] : [])],
      gives: [['/box/out/results.txt', files.found], ...(files.pictures ? [['/box/out/window', files.pictures]] : []), ...(files.packages ? [['/box/out/packages', files.packages]] : []), ...(files.lines ? [['/box/out/lines.json', files.lines]] : []), ...(files.proof ? [['/box/out/proof.json', files.proof]] : [])],
    },
    // It waits while a person is in it.
    shell: { image, command: ['bash', '-lc', `${checkout}\ntouch ${READY}\nexec sleep infinity`], takes: sources },
  };
}

/**
 * The containers that try a package on one system. The first has a network, and its image is thrown away after a run
 * that passed. With `isMove` there is one for the update from the app of Electron, and one for that from an earlier version. `files` are on this computer.
 */
export function installContainers({ system, image, files, isMove = false }) {
  const { kind, base } = INSTALL_BASES[system];
  const takes = [[files.script, '/install.sh'], [files.input, '/box']];
  const again = [[files.script, '/install.sh'], [`${files.input}/in`, '/box']];
  return {
    fetch: { image: base, isSetup: true, hasNetwork: true, command: ['bash', '/install.sh', 'fetch', kind], takes, saveAs: image },
    // An image stays after a run that failed, so the package and the scripts of now go over the ones it has.
    play: {
      image, isInstall: true, isMove, command: ['bash', '/install.sh', isMove ? 'move' : 'play', kind], takes: again,
    },
    ...(isMove ? { update: { image, isInstall: true, isMove, command: ['bash', '/install.sh', 'update', kind], takes: again } } : {}),
  };
}

/** The container of a system that has to refuse a package. `npx kangentic` refuses such a system too, by the number it has for itself. */
export function refuseContainer({ kind, files, launcher }) {
  return {
    image: REFUSED_BASES[kind].base, isSetup: true, hasNetwork: true,
    command: ['bash', '/refuse.sh', kind, `/package.${kind}`, launcher],
    takes: [[files.script, '/refuse.sh'], [files.package, `/package.${kind}`]],
  };
}

/** Whether its numbers would be wrong with another run beside it. */
export function isMeasurement({ what, inside }) {
  return what === 'bench' || (what === 'window' && inside.some((part) => OPTIMIZED_PARTS.includes(part)));
}

/** The gigabytes that have to be free before a run starts. */
export function freeNeeded(environment = process.env) {
  const { PORT_BOX_FREE: free = '12' } = environment;
  if (!/^\d+$/.test(free)) throw new Error(`port-box: PORT_BOX_FREE is a whole number of gigabytes, not ${free}`);
  return Number(free);
}

/** The two pages that another computer built, and nothing when this one has to. */
export function builtPages(environment = process.env, exists = fs.existsSync) {
  const folder = environment.PORT_BOX_PAGES;
  if (!folder) return undefined;
  const pages = { screens: path.resolve(folder, 'screens'), viewer: path.resolve(folder, 'viewer') };
  for (const page of Object.values(pages)) if (!exists(page)) throw new Error(`port-box: PORT_BOX_PAGES has no ${path.basename(page)}`);
  return pages;
}

/** The file with the names of the functions in the page of a package. Whoever reads a report needs it, so a package keeps it. */
export function pageNamesOf(screens, read = (file) => fs.readFileSync(file, 'utf8')) {
  return path.join(ROOT, 'target', 'page-names', `${read(path.join(screens, 'page-number.txt')).trim()}.wasm`);
}

/** What asks for other programs than the usual ones, for the original, or for a browser that is fetched only with all the rest. */
const NOT_WITH_BUILT_PROGRAMS = ['--original', TOOLS, SCREENS, '--webkit'];

/** The folder of programs that another computer built, and nothing when the container has to compile them. */
export function builtPrograms({ what, inside, isSmall }, environment = process.env, exists = fs.existsSync) {
  const { PORT_BOX_PROGRAMS: folder, PORT_BOX_PAGES: pages } = environment;
  if (!folder || !['specs', 'proof'].includes(what) || isSmall || inside.some((word) => NOT_WITH_BUILT_PROGRAMS.includes(word))) return undefined;
  if (!pages) throw new Error('port-box: PORT_BOX_PROGRAMS needs PORT_BOX_PAGES, the pages that belong to these programs');
  if (!exists(path.resolve(folder, 'kangentic-app'))) throw new Error('port-box: PORT_BOX_PROGRAMS has no kangentic-app');
  return path.resolve(folder);
}

/** Says that a container for a person has its sources. */
const READY = '/box/out/ready';

const git = (...args) => execFileSync('git', ['-C', ROOT, ...args], { encoding: 'utf8' }).trim();

async function main() {
  const wishes = readArguments(process.argv.slice(2));
  const output = path.join(ROOT, 'dist', 'port-box');
  const results = path.join(output, 'results.txt');
  const proof = path.join(output, 'proof.json');
  // Now, so a run that finds nothing leaves no older one that looks like its own.
  for (const old of [results, proof]) fs.rmSync(old, { force: true });
  const pause = (milliseconds) => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, milliseconds);
  // Never gives up, unlike the one of port-check.mjs: this much more on a full computer would end programs of the user.
  const waitForMemory = memoryGate({ needed: freeNeeded() * GIGABYTE, longest: Infinity });
  const machine = openMachine();
  let folder;
  const removeFolder = () => { if (folder) fs.rmSync(folder, { recursive: true, force: true }); };
  const docker = openDocker({
    pause,
    waitForMemory,
    isAlone: isMeasurement(wishes),
    stopped: () => {
      removeFolder();
      machine.giveBack();
      process.exit(130);
    },
  });
  const whyNot = docker.whyNot();
  if (whyNot) {
    console.error(whyNot);
    return 2;
  }
  const changed = changedFiles();
  if (changed !== '') {
    console.error(`port-box: commit first. The container gets the last commit, and not what was changed since:\n${changed}`);
    return 2;
  }
  const commit = git('rev-parse', 'HEAD');
  const { image, base, setup } = imageOf(wishes.what);

  folder = fs.mkdtempSync(path.join(os.tmpdir(), `${NAME}-`));
  const inFolder = (name) => path.join(folder, name);
  const files = { setup: inFolder('setup.sh'), bundle: inFolder('source.bundle'), head: inFolder('head.txt'), found: inFolder('results.txt') };
  let hasResults = false;
  const makeImage = async (asked) => {
    console.log(`== making the image ${image}, once`);
    fs.writeFileSync(files.setup, setup);
    if (await docker.inContainer(asked) !== 0) throw new Error('port-box: the image could not be made. The reason is above');
  };
  const stopWatching = machine.watch();
  try {
    if (wishes.what === 'install' || wishes.what === 'moves') return await install(docker, wishes.inside, { folder, output, isMove: wishes.what === 'moves' });
    if (wishes.what === 'refuse') return await refuse(docker, wishes.inside, { folder, output });
    if (wishes.what === 'image') return await keptImage(docker, image, { file: path.resolve(wishes.file), make: () => makeImage(containers({ image, commit, wishes, files }).setup) });
    if (wishes.what === 'window') files.pictures = inFolder('window');
    if (wishes.what === 'package') files.packages = inFolder('packages');
    if (wishes.what === 'lines') files.lines = inFolder('lines.json');
    if (wishes.what === 'proof') files.proof = inFolder('proof.json');
    if (wishes.hasScreens) {
      waitForMemory();
      files.specPage = pageFor(wishes.isOriginal, wishes.inside.includes(TOOLS));
      if (!isClean() || git('rev-parse', 'HEAD') !== commit) throw new Error('port-box: the files changed while the page was built. Start again');
    } else if (['window', 'package', 'bench', 'tools', 'proof'].includes(wishes.what) || (wishes.what === 'specs' && !wishes.isOriginal)) {
      const isSmall = ['package', 'bench'].includes(wishes.what) || wishes.isSmall || wishes.inside.some((part) => OPTIMIZED_PARTS.includes(part));
      const kind = wishes.profiles ? ['--names'] : isSmall ? ['--small'] : [];
      // Those are the ones without the tools and not small, so any other wish is built here.
      const pages = kind.length === 0 && !wishes.inside.includes(TOOLS) ? builtPages() : undefined;
      Object.assign(files, pages ?? (wishes.hasBuiltScreens ? screensHere() : buildScreens(waitForMemory, kind, wishes.inside.includes(TOOLS))));
      if (wishes.what === 'package') {
        files.pageNames = pageNamesOf(files.screens);
        // The container has another home folder, so it cannot find this one.
        if (namesFolder(fs.readFileSync(files.pageNames), os.homedir())) throw new Error('port-box: the home folder of this computer is written into the page');
      }
      if (!isClean() || git('rev-parse', 'HEAD') !== commit) throw new Error('port-box: the files changed while the page was built. Start again');
    }
    // Both build the program that holds Chromium. Its archive is fetched once for this computer.
    if (['window', 'package'].includes(wishes.what)) files.chromium = await archiveIn(path.join(toolsFolder(), 'cef', 'archives'), readPin().archives[process.arch === 'arm64' ? 'linux_aarch64' : 'linux_x86_64']);
    files.programs = builtPrograms(wishes);
    // On GitHub the checkout of the container is this very one. A run that compiles nothing takes it as it is.
    if (files.programs && process.env.PORT_BOX_WORK) delete files.bundle;
    const asked = containers({ image, base, commit, wishes, files });
    if (!docker.hasImage(image)) await makeImage(asked.setup);

    console.log(`== playing commit ${commit}`);
    if (files.bundle) git('bundle', 'create', '--quiet', files.bundle, 'HEAD');
    const fetched = await docker.inContainer(asked.packages);
    if (fetched !== 0) throw new Error('port-box: the packages could not be fetched. The reason is above');

    if (wishes.what === 'shell') return await shell(docker, asked.shell);

    const about = [wishes.what, ...wishes.inside].join(' ');
    fs.writeFileSync(files.head, `port-box ${about}\ncommit ${commit}\nimage ${image}\nstarted ${new Date().toISOString()}\n\n`);
    const status = await docker.inContainer(asked.play);
    hasResults = fs.existsSync(files.found);
    if (!hasResults) {
      console.error('port-box: the run gave no results. The reason is above');
      return status || 2;
    }
    fs.mkdirSync(output, { recursive: true });
    fs.copyFileSync(files.found, results);
    if (files.pictures && fs.existsSync(files.pictures)) {
      const pictures = path.join(output, 'window');
      fs.rmSync(pictures, { recursive: true, force: true });
      fs.cpSync(files.pictures, pictures, { recursive: true });
      console.log(`Pictures: ${path.relative(ROOT, pictures)}`);
    }
    if (files.packages && fs.existsSync(files.packages)) {
      const packages = path.join(output, 'packages');
      fs.rmSync(packages, { recursive: true, force: true });
      fs.cpSync(files.packages, packages, { recursive: true });
      console.log(`Packages: ${path.relative(ROOT, packages)}`);
    }
    if (files.proof && fs.existsSync(files.proof)) fs.copyFileSync(files.proof, proof);
    if (files.lines && fs.existsSync(files.lines)) {
      const lines = path.join(ROOT, 'dist', 'port-lines', 'linux.json');
      fs.mkdirSync(path.dirname(lines), { recursive: true });
      // Each place keeps its own counts, so what the other one counted is only here.
      const [before, now] = [lines, files.lines].map((file) => (fs.existsSync(file) ? JSON.parse(fs.readFileSync(file, 'utf8')) : { files: {} }));
      fs.writeFileSync(lines, `${JSON.stringify({ ...now, files: joinKept(before.files, now.files) })}\n`);
      console.log(`Lines: ${path.relative(ROOT, lines)}`);
    }
    console.log(`Results: ${path.relative(ROOT, results)}`);
    return status ?? 2;
  } finally {
    stopWatching();
    const memory = machine.end();
    if (memory) console.log(memory);
    if (memory && hasResults) fs.appendFileSync(results, `${memory}\n`);
    removeFolder();
  }
}

/** Takes the image from a file. When that has another one, or is not there, the image is made and the file is written. */
export async function keptImage(docker, image, { file, make, exists = fs.existsSync }) {
  if (!docker.hasImage(image) && exists(file)) {
    docker.load(file);
    console.log(docker.hasImage(image) ? `== the image ${image} came from the file` : `== the file has another image than ${image}`);
    if (docker.hasImage(image)) return 0;
  }
  if (!docker.hasImage(image)) await make();
  fs.mkdirSync(path.dirname(file), { recursive: true });
  docker.save(image, file);
  console.log(`== the image ${image} is in the file`);
  return 0;
}

/** The one package of a kind in a folder. */
function packageIn(folder, kind, maker) {
  const found = fs.existsSync(folder) ? fs.readdirSync(folder).filter((name) => name.endsWith(`.${kind}`)) : [];
  if (found.length !== 1) throw new Error(`port-box: there is not one ${kind} in ${path.relative(ROOT, folder)}. ${maker}`);
  return path.join(folder, found[0]);
}

/** Tries the packages that `package` left on systems that are too old for them. */
async function refuse(docker, kinds, { folder, output }) {
  const script = path.join(folder, 'refuse.sh');
  fs.writeFileSync(script, fs.readFileSync(path.join(ROOT, 'scripts', 'port-box', 'refuse.sh'), 'utf8').replaceAll('\r\n', '\n'));
  const { MINIMUM_GLIBC: launcher } = createRequire(import.meta.url)('../packages/launcher/bin/kangentic.js');
  let failed = 0;
  for (const kind of kinds) {
    const one = packageIn(path.join(output, 'packages'), kind, 'Run package first');
    console.log(`== trying ${path.basename(one)} on ${REFUSED_BASES[kind].system}, which is too old for it`);
    if (await docker.inContainer(refuseContainer({ kind, files: { script, package: one }, launcher })) !== 0) failed += 1;
  }
  console.log(`Packages refused: ${failed > 0 ? 'failed' : 'passed'}`);
  return failed > 0 ? 1 : 0;
}

/** What a container that installs a package gets of this checkout. */
export const DRIVEN_BY = ['scripts/port-bench', 'scripts/port-spec', 'crates/app/drive/drive.mjs', 'crates/app/drive/drive-panes.mjs', 'crates/app/drive/drive-installed.mjs'];
export const MOVED_BY = [
  ...DRIVEN_BY, 'scripts/port-box/move.mjs', 'scripts/port-box/update.mjs', 'scripts/port-moves', 'scripts/port-box/keyring.mjs', 'scripts/port-tools/relay.mjs', 'scripts/port-old-app.mjs', 'scripts/port-release-files.mjs',
  'crates/main/program/identity.json', 'tests/fixtures/mock-claude.js',
];

/** Tries the packages that `package` left, each on its own system. With `isMove` an installed app of Electron updates to them. */
async function install(docker, systems, { folder, output, isMove }) {
  const packages = path.join(output, 'packages');
  const script = path.join(folder, 'install.sh');
  fs.writeFileSync(script, fs.readFileSync(path.join(ROOT, 'scripts', 'port-box', 'install.sh'), 'utf8').replaceAll('\r\n', '\n'));
  let failed = 0;
  for (const system of systems) {
    const { kind } = INSTALL_BASES[system];
    const one = packageIn(packages, kind, 'Run package first');
    const old = isMove ? packageIn(path.join(output, 'old'), kind, 'scripts/port-old-app.mjs builds it') : undefined;
    // Becomes /box. The scripts that drive the window need one npm package.
    const input = path.join(folder, system);
    const checkout = path.join(input, 'in', 'checkout');
    fs.mkdirSync(checkout, { recursive: true });
    fs.copyFileSync(one, path.join(input, 'in', path.basename(one)));
    if (old) {
      // Every release has it, and an app in the home folder is unpacked from it on an rpm system too.
      const deb = packageIn(packages, 'deb', 'Run package first');
      fs.copyFileSync(deb, path.join(input, 'in', path.basename(deb)));
      const before = packageIn(path.join(output, 'before'), kind, 'Put the packages of an earlier version there');
      for (const [name, file] of [['old', old], ['before', before]]) {
        fs.mkdirSync(path.join(input, 'in', name));
        fs.copyFileSync(file, path.join(input, 'in', name, path.basename(file)));
      }
      const opener = path.join(output, 'phone', 'phone_after_update');
      if (!fs.existsSync(opener)) throw new Error('port-box: dist/port-box/phone has no phone_after_update. It is an example of kangentic-mobile-bridge, built on Ubuntu 24.04');
      fs.copyFileSync(opener, path.join(input, 'in', 'phone_after_update'));
      // An artifact of GitHub loses the right to run.
      fs.chmodSync(path.join(input, 'in', 'phone_after_update'), 0o755);
      // It needs npm packages, and all else here plays without them.
      const { buildProtocol } = await import('./port-tools/relay.mjs');
      await buildProtocol(path.join(checkout, 'protocol.mjs'));
    }
    for (const part of isMove ? MOVED_BY : DRIVEN_BY) {
      fs.cpSync(path.join(ROOT, part), path.join(checkout, part), { recursive: true });
    }
    fs.cpSync(webSocketPackage(), path.join(checkout, 'node_modules', 'ws'), { recursive: true });
    const mark = createHash('sha256').update(fs.readFileSync(script))
      .update(fs.readFileSync(one)).update(old ? fs.readFileSync(old) : '').digest('hex').slice(0, 12);
    const image = `${NAME}:${isMove ? 'move' : 'install'}-${system}-${mark}`;
    // One of another package that failed is of no use any more. Its full name is in a file, so no list is gone through.
    const kept = path.join(output, `${isMove ? 'move' : 'install'}-${system}.txt`);
    const before = fs.existsSync(kept) ? fs.readFileSync(kept, 'utf8') : image;
    if (before !== image) docker.removeImage(before);
    fs.writeFileSync(kept, image);
    const asked = installContainers({ system, image, files: { script, input }, isMove });
    console.log(`== ${isMove ? 'updating the app of Electron and an earlier version to' : 'trying'} ${path.basename(one)} on ${system}`);
    const status = docker.hasImage(image) ? 0 : await docker.inContainer(asked.fetch);
    // The second one says something also when the first one failed.
    const plays = status === 0 ? [asked.play, asked.update].filter(Boolean) : [];
    let hasFailed = status !== 0;
    for (const play of plays) hasFailed = await docker.inContainer(play) !== 0 || hasFailed;
    if (hasFailed) failed += 1;
    // After a failure it stays, so the next try starts at the failure.
    else docker.removeImage(image);
  }
  console.log(`${isMove ? 'Updates' : 'Packages installed'}: ${failed > 0 ? 'failed' : 'passed'}`);
  return failed > 0 ? 1 : 0;
}

/** A worktree can be without packages of its own, and stands inside the checkout that has them. */
function webSocketPackage() {
  for (let folder = ROOT; ; folder = path.dirname(folder)) {
    const place = path.join(folder, 'node_modules', 'ws');
    if (fs.existsSync(place)) return fs.realpathSync(place);
    if (path.dirname(folder) === folder) throw new Error('port-box: the npm package ws is not installed');
  }
}

/**
 * What Git knows of this checkout and the last commit has not. Without the right to run a file: on Linux `npm ci` gives it to the
 * program of each of our own packages, and the container gets the commit, which has none of that.
 */
export const changedFiles = () => git('-c', 'core.fileMode=false', 'status', '--porcelain', '--untracked-files=no');

const isClean = () => changedFiles() === '';

/** The page the port shows and the one of the viewer, built on this computer. The container gets a copy. A number is taken of the one a package holds. */
function buildScreens(waitForMemory, switches, withTools) {
  waitForMemory();
  const features = withTools ? ['--features', 'devtools'] : [];
  const { status } = spawnSync('cargo', ['run', ...FROM_A_COPY, '-p', 'kangentic-app', ...features, '--', 'screens', ...switches], { cwd: ROOT, stdio: 'inherit', windowsHide: true });
  if (status !== 0) throw new Error('port-box: the page could not be built. The reason is above');
  return SCREENS_HERE;
}

const SCREENS_HERE = { screens: path.join(ROOT, 'crates', 'app', 'screens'), viewer: path.join(ROOT, 'target', 'debug', 'artifact-viewer') };

/** Those that another computer built. Its tools for that are there for one processor only. */
function screensHere() {
  for (const file of [path.join(SCREENS_HERE.screens, 'page-number.txt'), SCREENS_HERE.viewer]) {
    if (!fs.existsSync(file)) throw new Error(`port-box: ${BUILT_SCREENS} finds no ${path.relative(ROOT, file)}. cargo run -p kangentic-app -- screens --small makes it`);
  }
  return SCREENS_HERE;
}

/** Gives a person the container. It ends with their shell. */
export async function shell(docker, asked, { open = (args) => spawnSync('docker', args, { stdio: 'inherit' }).status, look = 500 } = {}) {
  let hasEnded = false;
  const waiting = docker.inContainer(asked);
  const ended = waiting.then(() => { hasEnded = true; }, () => { hasEnded = true; });
  while (!hasEnded && !docker.isRunning()) {
    await Promise.race([ended, new Promise((resolve) => { setTimeout(resolve, look); })]);
  }
  // Refused, or it could not take the sources. The first throws here.
  if (hasEnded) return await waiting || 2;
  const status = open(docker.shellArguments(`until [ -e ${READY} ]; do sleep 1; done\ncd /box/work/source\nexec bash -l`));
  docker.removeOwn();
  await waiting;
  return status ?? 2;
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  // On GitHub each job says what it used, as those of port-ci.mjs do.
  const meter = process.env.CI ? openMeter(ROOT) : undefined;
  if (meter) console.log(`== ${computerLine(ROOT)}`);
  try {
    process.exitCode = await main();
  } catch (error) {
    console.error(error instanceof Error ? error.message : String(error));
    process.exitCode = 2;
  }
  const found = path.join(ROOT, 'dist', 'port-box', 'results.txt');
  if (process.exitCode !== 0 && fs.existsSync(found)) annotate(process.argv.slice(2).join(' '), fs.readFileSync(found, 'utf8').replaceAll(/^passed {2}.*\r?\n/gm, ''));
  if (meter) console.log(`== ${process.argv.slice(2).join(' ')}: ${meterLine(meter.end())}`);
}
