// Records what the windows of `src/renderer/pop-out/` do. Run it from the repository's root:
//
//   node crates/renderer/stores/board/fixtures/record-pop-out.mts           writes the recordings
//   node crates/renderer/stores/board/fixtures/record-pop-out.mts --check   fails when one is out of date
//
// scripts/port-record.mjs runs functions. These are components, whose texts need Lingui's compiler and which
// draw what other crates own. So they run here, on React itself, with stand-ins for those parts.
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import babel from '@babel/core';
import esbuild from 'esbuild';
import ts from 'typescript';

const fixtures = import.meta.dirname;
const root = path.resolve(fixtures, '../../../../..');

/** What `record/pop-out-parts.ts` stands in for, below `src/renderer/`. */
const PARTS = [
  'components/Tooltip', 'components/ErrorBoundary', 'components/PanelErrorBoundary', 'components/CenteredSpinner',
  'components/layout/ToastContainer', 'components/dictation/WindowDictation', 'components/browser/BrowserPane',
  'components/shell-pane/ShellPane', 'components/stats/LazyStatsDashboard', 'components/monitor/LazyMonitor',
  'components/monitor/MonitorDetailLayer', 'components/monitor/useMonitorDetailOwnership',
  'components/knowledge-graph/LazyKnowledgeGraph', 'components/knowledge-graph/KnowledgeGraphDetailLayer',
  'components/workflows/WorkflowsPageBody', 'components/workflows/WorkflowsDetailLayer',
  'components/workflows/useWorkflowsDetailOwnership', 'components/command-bar/CommandTerminalLayer',
  'components/command-bar/CommandTerminalBrowserHost', 'components/dialogs/task-detail/changes/ChangesPanel',
  'components/dialogs/task-detail/changes/DiffViewer', 'components/dialogs/task-detail/changes/DiffErrorBoundary',
  'components/dialogs/task-detail/changes/diff-content', 'components/dialogs/task-detail/changes/open-file-window',
  'components/dialogs/task-detail/completed/useTaskReport',
  'components/dialogs/task-detail/completed/CompletedChangesTab',
  'components/dialogs/task-detail/completed/CompletedChangesEmpty', 'components/artifacts/artifacts-first-save',
  'lib/session-update-coalescer', 'monacoConfig', 'utils/escape-ownership', 'window-manager/index',
  'window-manager/bridge/useDetailOwnershipSync', 'window-manager/dnd/useWindowResize',
  'window-manager/store/window-close-registry',
];
const parts = path.join(fixtures, 'record/pop-out-parts.ts');

/** The top names of a file that it does not export, so that a scenario can put them back. As in port-record.mjs. */
function hiddenNames(file: string, text: string): string[] {
  const { statements } = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, false);
  return statements.flatMap((statement) => {
    if (!ts.isVariableStatement(statement)) return [];
    if (statement.modifiers?.some(({ kind }) => kind === ts.SyntaxKind.ExportKeyword || kind === ts.SyntaxKind.DeclareKeyword)) return [];
    return statement.declarationList.declarations.flatMap(({ name }) => (ts.isIdentifier(name) ? [name.text] : []));
  }).filter((name) => !new RegExp(`export (default|\\{[^}]*\\b)${name}\\b`).test(text));
}

const bundle = await esbuild.build({
  entryPoints: [path.join(fixtures, 'record/pop-out-scenarios.ts')],
  absWorkingDir: root,
  tsconfig: path.join(root, 'tsconfig.json'),
  bundle: true,
  write: false,
  platform: 'node',
  format: 'cjs',
  jsx: 'automatic',
  metafile: true,
  logLevel: 'error',
  define: { __KANGENTIC_DEV__: 'false', 'import.meta.env': '{}', 'process.env.NODE_ENV': '"production"' },
  loader: { '.css': 'empty', '.wav': 'empty', '.svg': 'empty', '.png': 'empty' },
  plugins: [{
    name: 'originals',
    setup(builder) {
      builder.onResolve({ filter: /^monaco-editor$/ }, () => ({ path: parts }));
      builder.onLoad({ filter: /[\\/]src[\\/].*\.tsx?$/ }, ({ path: file }) => {
        const name = path.relative(path.join(root, 'src/renderer'), file).replaceAll('\\', '/').replace(/\.tsx?$/, '');
        if (PARTS.includes(name)) return { contents: `export * from ${JSON.stringify(parts)};`, resolveDir: root };
        let text = fs.readFileSync(file, 'utf8');
        const hidden = hiddenNames(file, text);
        if (/@lingui\/(react|core)\/macro/.test(text)) {
          text = babel.transformSync(text, {
            filename: file,
            configFile: false,
            babelrc: false,
            parserOpts: { plugins: ['typescript', 'jsx'] },
            plugins: ['@lingui/babel-plugin-lingui-macro'],
          })?.code ?? '';
        }
        if (hidden.length > 0) text += `\nexport { ${hidden.join(', ')} };\n`;
        return { contents: text, loader: path.extname(file).slice(1) as 'ts' | 'tsx', resolveDir: path.dirname(file) };
      });
    },
  }],
});
const code = bundle.outputFiles[0].text;
const sources = Object.keys(bundle.metafile.inputs)
  .map((file) => file.replaceAll('\\', '/'))
  .filter((file) => file.startsWith('src/') && !PARTS.some((part) => file.startsWith(`src/renderer/${part}.`)))
  .sort();

/** Values as port-record.mjs writes them, so the tests read both kinds of recording alike. */
function plain(value: unknown): unknown {
  if (value === undefined) return { $js: 'undefined' };
  if (value instanceof Map) return Object.fromEntries([...value].map(([key, member]) => [key, plain(member)]));
  if (value instanceof Set) return [...value].map(plain);
  if (Array.isArray(value)) return value.map(plain);
  if (value === null || typeof value !== 'object') return value;
  return Object.fromEntries(Object.entries(value).map(([key, member]) => [key, plain(member)]));
}

type Recordings = Record<string, { input: unknown[]; output: unknown }[]>;
type Exports = { default: () => Promise<Recordings>; mac: () => Promise<Recordings> };

/** The originals, loaded anew as on that system. */
function load(recordPlatform: string): Exports {
  Object.assign(globalThis, { recordPlatform });
  const module = { exports: {} as Exports };
  new Function('require', 'module', 'exports', code)(createRequire(import.meta.url), module, module.exports);
  return module.exports;
}

const recordings = { ...await load('win32').default(), ...await load('darwin').mac() };
for (const [name, cases] of Object.entries(recordings)) {
  const lines = cases.map((one) => `    ${JSON.stringify(plain(one))}`).join(',\n');
  const recording = `{\n  "sources": ${JSON.stringify(sources)},\n  "cases": [\n${lines}\n  ]\n}\n`;
  const file = path.join(fixtures, `${name}.json`);
  if (!process.argv.includes('--check')) fs.writeFileSync(file, recording);
  else if (fs.readFileSync(file, 'utf8').replaceAll('\r\n', '\n') !== recording) throw new Error(`${name} is out of date`);
  console.log(`${name}: ${cases.length} cases`);
}
