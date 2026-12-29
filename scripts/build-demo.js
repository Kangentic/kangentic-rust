#!/usr/bin/env node
/**
 * Build the web demo: `npm run build:demo [-- --base=/kangentic/]`.
 *
 *   --base=/kangentic/   where the host serves it, `/demo/` by default
 *   --outDir <folder>    `dist/demo` by default
 *   --quick              the app's page in minutes and larger, for a look
 *   --original           the demo of the original in `src/`, into `dist/demo-original`. The screens are compared with it.
 *
 * The demo itself is demo/build.mts. With --original this pins NODE_ENV=production before Vite starts, for the same
 * reason scripts/build.js does: Vite keeps an ambient NODE_ENV, and a shell that exports "development" (an IDE, a parent
 * process) silently ships React's development build in a bundle that reports success. demo/vite.config.mts refuses to
 * build unless the value is pinned. Every other argument is forwarded to `vite build` then.
 */
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const projectDir = path.resolve(__dirname, '..');
const given = process.argv.slice(2);
const isOriginal = given.includes('--original');
const forwarded = given.filter((argument) => argument !== '--original');

function fail(message) {
  console.error(`[build:demo] ${message}`);
  process.exit(1);
}

// A Git Bash shell on Windows rewrites a leading-slash argument into a Windows path before node
// ever sees it ("--base=/kangentic/" arrives as "--base=C:/Program Files/Git/kangentic/"), and
// a deploy on that base would 404 every asset, so refuse it here.
for (const argument of forwarded) {
  const match = /^--base=(.*)$/.exec(argument);
  if (match && !match[1].startsWith('/')) {
    fail(`--base must start with a slash, got ${JSON.stringify(match[1])}. On Windows a Git Bash shell rewrites the value; run from PowerShell or set MSYS_NO_PATHCONV=1.`);
  }
}

if (isOriginal) buildOriginal();
else {
  buildDemo().catch((error) => {
    console.error(error instanceof Error ? error.stack : error);
    process.exit(1);
  });
}

function buildOriginal() {
  const previous = process.env.NODE_ENV;
  process.env.NODE_ENV = 'production';
  console.log(`[build:demo] NODE_ENV pinned to production${previous && previous !== 'production' ? ` (shell had "${previous}")` : ''}`);

  // The i18n catalog gate, as scripts/build.js runs it: this is a production renderer, which
  // keeps only message IDs, so a stale catalog would show them raw. After the argument check,
  // which needs nothing.
  try {
    const { assertNodeSupportsLingui, checkCatalogs } = require('./i18n-catalogs');
    assertNodeSupportsLingui();
    checkCatalogs(projectDir);
  } catch (error) {
    console.error(error instanceof Error ? error.message : error);
    process.exit(1);
  }

  // The config imports extensionless .ts files from src/ and tests/captures/, which Vite's native
  // config loader cannot load. Vite 8 already defaults to the bundle loader, and its own warning
  // says `native` is planned to become the default in a later major, so the build pins `bundle`.
  // That warning prints on every bundle-loaded build, so the spawn env sets
  // VITE_CONFIG_NATIVE_IGNORE_WARNING to silence it. Remove the env var together with the pin.
  const viteBin = path.join(projectDir, 'node_modules', 'vite', 'bin', 'vite.js');
  const args = [viteBin, 'build', '--configLoader', 'bundle', '--config', path.join(projectDir, 'demo', 'vite.config.mts'), ...forwarded];
  const env = { ...process.env, VITE_CONFIG_NATIVE_IGNORE_WARNING: 'true' };
  const result = spawnSync(process.execPath, args, { cwd: projectDir, stdio: 'inherit', env });
  if (result.error) {
    console.error('[build:demo] could not start vite:', result.error);
    process.exit(1);
  }
  process.exit(result.status ?? 1);
}

/** The options of demo/build.mts. An argument nobody reads is refused, so that a typo does not build something else. */
function readOptions() {
  const options = { base: '/demo/', outDir: '', quick: false };
  for (let index = 0; index < forwarded.length; index += 1) {
    const argument = forwarded[index];
    const [name, joined] = argument.split(/=(.*)/s);
    if (argument === '--quick') options.quick = true;
    else if (name === '--base' || name === '--outDir') {
      const value = joined ?? forwarded[(index += 1)];
      if (!value) fail(`${name} needs a value`);
      options[name.slice(2)] = value;
    } else fail(`unknown argument ${argument}`);
  }
  if (!/^\/([\w.-]+\/)*$/.test(options.base)) fail(`--base has to start and end with a slash, got ${JSON.stringify(options.base)}`);
  return options;
}

async function buildDemo() {
  const options = readOptions();
  const { build } = require('esbuild');
  // Inside the checkout, so that what is left out of the bundle is found in its node_modules.
  const bundle = path.join(projectDir, 'dist', 'demo-build', 'build.cjs');
  await build({
    entryPoints: [path.join(projectDir, 'demo', 'build.mts')],
    outfile: bundle,
    bundle: true,
    platform: 'node',
    format: 'cjs',
    target: 'node24',
    packages: 'external',
    logLevel: 'warning',
    plugins: [ownFolders()],
  });
  // A folder that was given is one of the caller's place. The bundle finds the repo by the place it is loaded in.
  const outDir = options.outDir ? path.resolve(options.outDir) : path.join(projectDir, 'dist', 'demo');
  process.chdir(projectDir);
  const { buildDemo: run } = require(bundle);
  await run({ ...options, outDir });
}

/** A file in the bundle keeps its own `__dirname`, by which some of the demo's helpers find their recordings. */
function ownFolders() {
  return {
    name: 'own-folders',
    setup(build) {
      build.onLoad({ filter: /\.(ts|mts)$/ }, ({ path: file }) => {
        const source = fs.readFileSync(file, 'utf8');
        if (!source.includes('__dirname') || file.includes('node_modules')) return null;
        return { contents: `const __dirname = ${JSON.stringify(path.dirname(file))};\n${source}`, loader: 'ts' };
      });
    },
  };
}
