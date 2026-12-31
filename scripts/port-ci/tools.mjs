// Fetches the programs that build the page, to where scripts/port-spec/build-page.mjs and `dx` look for them, and the one that keeps
// what the compiler made of our crates.
//
// By their hashes: a release on GitHub can be changed by whoever owns it. `dx` as its makers built it can report its use to them.
// build-page.mjs turns that off for each build. On a computer of a person the one of `cargo install` is used.
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

export const DX_VERSION = '0.7.10';
export const TAILWIND_VERSION = '4.3.5';
export const SCCACHE_VERSION = '0.19.0';
/** As scripts/port-box/setup.sh has it for the container. */
export const LLVM_COV_VERSION = '0.9.4';

export const DOWNLOADS = {
  linux: {
    dx: {
      url: `https://github.com/DioxusLabs/dioxus/releases/download/v${DX_VERSION}/dx-x86_64-unknown-linux-gnu.tar.gz`,
      sha256: '4363e4ed2a3f1eb7f4d38d2d59aed59ce43271c44c16b425e92c89a64761fbe7',
    },
    tailwind: {
      url: `https://github.com/tailwindlabs/tailwindcss/releases/download/v${TAILWIND_VERSION}/tailwindcss-linux-x64`,
      sha256: 'e47695cee3f0d90623a91f3939b08bdee610eb5ad99340adff9d4145b284d6cc',
    },
  },
};

const sccache = (target, sha256) => ({
  url: `https://github.com/mozilla/sccache/releases/download/v${SCCACHE_VERSION}/sccache-v${SCCACHE_VERSION}-${target}.tar.gz`,
  folder: `sccache-v${SCCACHE_VERSION}-${target}`,
  sha256,
});

/** By the name Node has for the system. The one for Linux needs nothing of it, so it runs in the test container too. */
export const SCCACHE = {
  linux: sccache('x86_64-unknown-linux-musl', 'aa73c7270c997894038c0d8f0d297865f57569e1687883322bc431713d4bb9dd'),
  win32: sccache('x86_64-pc-windows-msvc', '130e4f8eb672e76590e9993c2ab890c4763b88238577bb11d8062158c7698353'),
};

/** What counts the lines a test runs. The container has its own, so this is the one for Windows. */
export const LLVM_COV = {
  url: `https://github.com/taiki-e/cargo-llvm-cov/releases/download/v${LLVM_COV_VERSION}/cargo-llvm-cov-x86_64-pc-windows-msvc.tar.gz`,
  sha256: '143edde62449357235268790a7a30577636d977100e37e5177b91ded2c84389f',
};

/** Makes a page of what the compiler gave, on Windows. It works only with the version of the library in Cargo.lock. `dx` fetches its own. */
export const BINDGEN_VERSION = '0.2.120';
export const BINDGEN = {
  url: `https://github.com/wasm-bindgen/wasm-bindgen/releases/download/${BINDGEN_VERSION}/wasm-bindgen-${BINDGEN_VERSION}-x86_64-pc-windows-msvc.tar.gz`,
  sha256: 'd8ebacbfdbee70ffdcda0bbfefd99a645aee35ba31ba77dfa3b083f031674977',
};

/** Tauri's bundler, as crates/app/src/tooling/package.rs wants it. Linux needs none. */
export const BUNDLER_VERSION = '2.13.1';
const bundler = (target, sha256) => ({ url: `https://github.com/tauri-apps/tauri/releases/download/tauri-cli-v${BUNDLER_VERSION}/cargo-tauri-${target}.zip`, sha256 });
export const BUNDLER = {
  'win32-x64': bundler('x86_64-pc-windows-msvc', 'b4ecddd30c3150e0c9ca829a2b65d8c56e03adfb94bb9bb2437cafb2c0b32f3c'),
  'darwin-arm64': bundler('aarch64-apple-darwin', '226c0e0983c7f94df459997f673a8a118c63771b0175f6acf5a21b9307f2f468'),
  'darwin-x64': bundler('x86_64-apple-darwin', 'e6e9fbb485e76150007e0977da7739195d1ff001b1eb9d0c59449871db4f9bc7'),
};

export async function fetchBundler(folder, platform = process.platform, processor = process.arch) {
  const wanted = BUNDLER[`${platform}-${processor}`];
  if (!wanted) throw new Error(`There is no bundler for ${platform} on ${processor} here`);
  const program = path.join(folder, platform === 'win32' ? 'cargo-tauri.exe' : 'cargo-tauri');
  if (fs.existsSync(program)) return program;
  fs.mkdirSync(folder, { recursive: true });
  const packed = path.join(folder, 'cargo-tauri.zip');
  fs.writeFileSync(packed, await fetched(wanted));
  // The one of Windows itself opens a zip, and the one that Git brings does not.
  const tar = platform === 'win32' ? path.join(process.env.SystemRoot ?? 'C:\\Windows', 'System32', 'tar.exe') : 'tar';
  const { status } = spawnSync(tar, ['-xf', 'cargo-tauri.zip'], { cwd: folder, stdio: 'inherit' });
  fs.rmSync(packed);
  if (status !== 0 || !fs.existsSync(program)) throw new Error('cargo-tauri could not be unpacked');
  fs.chmodSync(program, 0o755);
  return program;
}

/** Puts it where scripts/port-lines.mjs looks. One that is there stays. */
export async function fetchLineCounter(folder) {
  const program = path.join(folder, 'cargo-llvm-cov.exe');
  if (fs.existsSync(program)) return program;
  fs.mkdirSync(folder, { recursive: true });
  const packed = path.join(folder, 'cargo-llvm-cov.tar.gz');
  fs.writeFileSync(packed, await fetched(LLVM_COV));
  const { status } = spawnSync('tar', ['-xzf', 'cargo-llvm-cov.tar.gz'], { cwd: folder, stdio: 'inherit' });
  fs.rmSync(packed);
  if (status !== 0 || !fs.existsSync(program)) throw new Error('cargo-llvm-cov could not be unpacked');
  return program;
}

/** Puts wasm-bindgen at the place where scripts/port-page-tests.mjs looks. One that is there stays. */
export async function fetchBindgen(program) {
  if (fs.existsSync(program)) return program;
  if (process.platform !== 'win32') throw new Error('This one is for Windows. Here a preview gets it: cargo run -p kangentic-app -- live');
  const folder = path.dirname(program);
  fs.mkdirSync(folder, { recursive: true });
  const packed = path.join(folder, 'wasm-bindgen.tar.gz');
  fs.writeFileSync(packed, await fetched(BINDGEN));
  const { status } = spawnSync('tar', ['-xzf', 'wasm-bindgen.tar.gz', '--strip-components=1'], { cwd: folder, stdio: 'inherit' });
  fs.rmSync(packed);
  if (status !== 0 || !fs.existsSync(program)) throw new Error('wasm-bindgen could not be unpacked');
  return program;
}

/** Puts sccache into a folder and gives back its place. */
export async function fetchSccache(folder, platform = process.platform) {
  const wanted = SCCACHE[platform];
  if (!wanted) throw new Error(`There is no sccache for ${platform} here`);
  const program = path.join(folder, wanted.folder, platform === 'win32' ? 'sccache.exe' : 'sccache');
  if (fs.existsSync(program)) return program;
  fs.mkdirSync(folder, { recursive: true });
  const packed = path.join(folder, 'sccache.tar.gz');
  fs.writeFileSync(packed, await fetched(wanted));
  // By its name alone, because another tar on Windows takes the colon of a drive for a computer.
  const { status } = spawnSync('tar', ['-xzf', 'sccache.tar.gz'], { cwd: folder, stdio: 'inherit' });
  fs.rmSync(packed);
  if (status !== 0 || !fs.existsSync(program)) throw new Error('sccache could not be unpacked');
  return program;
}

/** A server gave another file than the one that was looked at. That is never passed over. */
export class ChangedFile extends Error {}

const TRIES = 3;
/** The largest one takes a few seconds. One that stands still would else hold its job until the job's own limit. */
const LONGEST_FETCH = 2 * 60_000;

/** A server that does not answer is asked again. One that gives another file is not, because that is no accident of the network. */
export async function fetched({ url, sha256 }, { ask = fetch, pause = 5000, say = console.log } = {}) {
  for (let count = 1; ; count += 1) {
    try {
      const response = await ask(url, { signal: AbortSignal.timeout(LONGEST_FETCH) });
      if (!response.ok) throw new Error(`it answered ${response.status}`);
      const bytes = Buffer.from(await response.arrayBuffer());
      const found = createHash('sha256').update(bytes).digest('hex');
      if (found !== sha256) throw new ChangedFile(`${url} is not the file it was: its hash is ${found}`);
      return bytes;
    } catch (error) {
      if (error instanceof ChangedFile) throw error;
      const reason = error instanceof Error ? error.message : String(error);
      if (count === TRIES) throw new Error(`${url} did not come in ${TRIES} tries: ${reason}`);
      say(`${url}, try ${count} of ${TRIES}: ${reason}`);
      await new Promise((resolve) => { setTimeout(resolve, pause); });
    }
  }
}

/**
 * What makes the program of a page smaller. `dx` fetches this version for a page when it is not there, also when `Dioxus.toml` leaves it out.
 * It asks once, says "installed" when nothing came, and the build then fails. The web demo's build uses it too.
 */
export const BINARYEN_VERSION = '127';
/** `dx` 0.7.10 looks for it in a folder with another number than the version it fetches. */
const BINARYEN_FOLDER = 'binaryen-129';
export const BINARYEN = {
  url: `https://github.com/WebAssembly/binaryen/releases/download/version_${BINARYEN_VERSION}/binaryen-version_${BINARYEN_VERSION}-x86_64-linux.tar.gz`,
  sha256: 'c8ebe5d00c978601086bcad33b2c80fcfe33d6a8b87b754ba4ea86a9a16cc316',
};

/** Puts it where `dx` and demo/build-files.mts look. */
async function fetchOptimizer(environment, get) {
  const tools = path.join(environment.DX_HOME || path.join(environment.XDG_DATA_HOME || path.join(os.homedir(), '.local', 'share'), '.dx'), 'tools');
  const folder = path.join(tools, BINARYEN_FOLDER);
  const program = path.join(folder, 'bin', 'wasm-opt');
  if (fs.existsSync(program)) return program;
  fs.mkdirSync(folder, { recursive: true });
  const packed = path.join(folder, 'binaryen.tar.gz');
  fs.writeFileSync(packed, await get(BINARYEN));
  const { status } = spawnSync('tar', ['-xzf', 'binaryen.tar.gz', '--strip-components=1'], { cwd: folder, stdio: 'inherit' });
  fs.rmSync(packed);
  if (status !== 0 || !fs.existsSync(program)) throw new Error('wasm-opt could not be unpacked');
  return program;
}

export async function fetchTools(environment = process.env, { get = fetched, platform = process.platform } = {}) {
  if (platform !== 'linux') throw new Error('The page is built on Linux in the workflow. Here `cargo run -p kangentic-app -- screens` says how to get the tools.');
  const data = environment.XDG_DATA_HOME || path.join(os.homedir(), '.local', 'share');
  const folder = path.join(data, 'kangentic-port', 'tools');
  const dx = path.join(folder, 'bin', 'dx');
  const tailwind = path.join(folder, `tailwindcss-${TAILWIND_VERSION}`, 'tailwindcss');
  for (const file of [dx, tailwind]) fs.mkdirSync(path.dirname(file), { recursive: true });
  if (!fs.existsSync(dx)) {
    const packed = path.join(folder, 'dx.tar.gz');
    fs.writeFileSync(packed, await get(DOWNLOADS.linux.dx));
    const { status } = spawnSync('tar', ['-xzf', packed, '-C', path.dirname(dx)], { stdio: 'inherit' });
    fs.rmSync(packed);
    if (status !== 0 || !fs.existsSync(dx)) throw new Error('dx could not be unpacked');
  }
  if (!fs.existsSync(tailwind)) fs.writeFileSync(tailwind, await get(DOWNLOADS.linux.tailwind));
  for (const file of [dx, tailwind]) fs.chmodSync(file, 0o755);
  await fetchOptimizer(environment, get);
  return folder;
}
