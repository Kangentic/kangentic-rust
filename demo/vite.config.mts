/**
 * The web build of the original desktop renderer: `npm run build:demo -- --original`.
 *
 * A SECOND Vite invocation, never a second entry in the shared config: scripts/build.js's
 * assertVendorChunksLazy walks every entry chunk of the Electron build, and electron-builder
 * ships `.vite/build/**`, so this build has a folder of its own and reuses the base config as a
 * factory. Production semantics are forced whatever the CLI mode: `__KANGENTIC_DEV__` folds to
 * false (no dev badge, no DevtoolsBootstrap), the Sentry sourcemap plugins are dropped by name,
 * and sourcemaps are off.
 *
 * This is the demo of the ORIGINAL, `npm run build:demo -- --original`, into `dist/demo-original`. The screens of the app
 * are compared with it (.claude/rules/rust-screens.md). The demo that visitors get is demo/build.mts.
 *
 * One plugin puts in what demo/assets.mts plans: the classic scripts ahead of the module bundle (demo/index.html
 * documents the order), and every other file. It also relocates the emitted HTML from `demo/index.html` to the outDir
 * root.
 *
 * `base` defaults to `/demo/`; the GitHub Pages deploy passes `--base=/kangentic/` on the CLI.
 */
import { defineConfig, normalizePath, type ConfigEnv, type Plugin, type PluginOption, type UserConfig } from 'vite';
import path from 'node:path';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';
import { buildSync, type BuildOptions } from 'esbuild';
import { SCENES } from '../tests/captures/scenes';
import { buildScenesManifest, DEMO_BASE, planDemoAssets, readAppVersion, type ViewerFile } from './assets.mts';

// Vite keeps an ambient NODE_ENV, and "development" from a shell or IDE ships React's development
// build plus every `import.meta.env.DEV` branch while the build still exits 0 (measured: the
// react-vendor chunk doubled to 383 KB). scripts/build-demo.js pins the value; a direct
// invocation from such a shell is refused rather than quietly shipping a dev bundle.
if (process.env.NODE_ENV !== 'production') {
  throw new Error(
    `[demo] Refusing to build: NODE_ENV is ${JSON.stringify(process.env.NODE_ENV)} rather than "production", `
    + 'so the bundle would carry development branches. Run "npm run build:demo" (scripts/build-demo.js pins it).',
  );
}

// The config bundler inlines ../vite.config.mts, whose module scope reads these. Cleared here
// as belt and braces; the plugin-name filter below is the load-bearing exclusion.
delete process.env.KANGENTIC_SENTRY_TOKEN;
delete process.env.SENTRY_AUTH_TOKEN;

const demoDir = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(demoDir, '..');
const DEMO_HTML_INPUT = path.join(demoDir, 'index.html');

interface ArtifactViewerBuild {
  ARTIFACT_VIEWER: { sourceDir: string; staticFiles: string[]; outFile: string };
  artifactViewerBuildOptions: (projectDir: string, outfile: string, options?: { minify?: boolean }) => BuildOptions;
}
const artifactViewerBuild = createRequire(import.meta.url)('../scripts/build-artifact-viewer.js') as ArtifactViewerBuild;

/**
 * The Artifacts view's canvas viewer, built with the options the desktop build uses
 * (scripts/build-artifact-viewer.js), as the files main's loopback server serves at `/viewer/`.
 */
function buildArtifactViewerFiles(): ViewerFile[] {
  const { ARTIFACT_VIEWER, artifactViewerBuildOptions } = artifactViewerBuild;
  const built = buildSync({ ...artifactViewerBuildOptions(repoRoot, path.join(repoRoot, ARTIFACT_VIEWER.outFile), { minify: true }), write: false });
  const script = built.outputFiles?.[0];
  if (!script) throw new Error('[demo] the artifact viewer bundle came out empty.');
  return [
    { name: ARTIFACT_VIEWER.outFile, source: script.contents },
    ...ARTIFACT_VIEWER.staticFiles.map((file) => ({ name: file, source: readFileSync(path.join(repoRoot, ARTIFACT_VIEWER.sourceDir, file)) })),
  ];
}

async function flattenPlugins(option: PluginOption): Promise<Plugin[]> {
  const resolved = await option;
  if (!resolved) return [];
  if (Array.isArray(resolved)) {
    const nested = await Promise.all(resolved.map((entry) => flattenPlugins(entry)));
    return nested.flat();
  }
  return [resolved];
}

function demoStaticSitePlugin(version: string): Plugin {
  let resolvedBase = DEMO_BASE;
  let emittedHtmlName = 'demo/index.html';
  let planned: ReturnType<typeof planDemoAssets> | null = null;
  const plan = (): ReturnType<typeof planDemoAssets> => planned ?? (planned = planDemoAssets(version, resolvedBase, buildArtifactViewerFiles()));
  return {
    name: 'kangentic:demo-static-site',
    enforce: 'post',
    configResolved(config) {
      resolvedBase = config.base;
      emittedHtmlName = normalizePath(path.relative(config.root, DEMO_HTML_INPUT));
    },
    transformIndexHtml: {
      order: 'pre',
      handler: () => plan().scripts.map((name) => ({
        tag: 'script',
        // Explicit: the default is head-prepend, ahead of <meta charset>.
        injectTo: 'head' as const,
        attrs: { src: `${resolvedBase}${name}`, 'vite-ignore': true },
      })),
    },
    generateBundle: {
      order: 'post',
      handler(_outputOptions, bundle) {
        for (const file of plan().files) this.emitFile({ type: 'asset', fileName: file.fileName, source: file.source });
        // The host the page hands over to when opened directly (demo/stage.html): the frame at
        // the site's 1600 by 1000, scaled to the window, so the recordings always fit.
        this.emitFile({ type: 'asset', fileName: 'stage.html', source: readFileSync(path.join(demoDir, 'stage.html'), 'utf8') });
        // The scene list the site reads at build time; unhashed, like the two entry pages.
        this.emitFile({ type: 'asset', fileName: 'scenes.json', source: buildScenesManifest(version) });
        console.log(`[demo] scenes.json emitted: ${Object.keys(SCENES).length} scenes`);

        const html = bundle[emittedHtmlName];
        if (html === undefined || html.type !== 'asset') {
          const htmlNames = Object.keys(bundle).filter((key) => key.endsWith('.html'));
          throw new Error(`[demo] vite:build-html did not emit "${emittedHtmlName}" (html files in the bundle: ${htmlNames.join(', ') || 'none'})`);
        }
        delete bundle[emittedHtmlName];
        this.emitFile({ type: 'asset', fileName: 'index.html', originalFileName: DEMO_HTML_INPUT, source: html.source });
      },
    },
  };
}

export default defineConfig(async ({ mode }: ConfigEnv): Promise<UserConfig> => {
  const baseConfigFactory = (await import('../vite.config.mts')).default;
  const baseConfig = baseConfigFactory({ mode: 'production', command: 'build', isSsrBuild: false, isPreview: false });
  const basePlugins = await flattenPlugins(baseConfig.plugins ?? []);
  const keptPlugins = basePlugins.filter((plugin) => !plugin.name.startsWith('sentry-'));
  const droppedCount = basePlugins.length - keptPlugins.length;
  console.log(`[demo] mode ${mode}: production semantics forced; Sentry plugins dropped: ${droppedCount}`);
  const version = readAppVersion();
  console.log(`[demo] app version stamped into the frame: ${version}`);

  return {
    ...baseConfig,
    mode: 'production',
    base: DEMO_BASE,
    define: { ...baseConfig.define, __KANGENTIC_DEV__: 'false' },
    plugins: [...keptPlugins, demoStaticSitePlugin(version)],
    build: {
      ...baseConfig.build,
      sourcemap: false,
      outDir: 'dist/demo-original',
      emptyOutDir: true,
      rolldownOptions: { ...baseConfig.build?.rolldownOptions, input: DEMO_HTML_INPUT },
    },
  };
});
