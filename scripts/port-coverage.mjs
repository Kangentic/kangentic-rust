// Adds up which originals the crates say they cover, so nothing is forgotten or ported twice.
//
//   node scripts/port-coverage.mjs                    totals per folder
//   node scripts/port-coverage.mjs --left src/main/git   the files under a folder no crate covers
//   node scripts/port-coverage.mjs --check            fail on a wrong path, a file claimed twice, a crate that covers what lies in
//                                                     another folder, and a stand-in for a library that needs the app
//   node scripts/port-coverage.mjs --open             what crates still take from a task that had not landed
//
// A crate declares its originals in its own Cargo.toml, so no two tasks edit the same list:
//
//   [package.metadata.port]
//   sources = ["src/main/git/git-quoted-path.ts"]
//   partial = [{ path = "src/main/git/base-ref.ts", left = "resolveBaseRef starts git" }]
//   open = [{ name = "removeWorktree", from = "src/main/git/worktree-manager.ts" }]
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { misplaced, needsTheApp, nested, strays } from './port-places.mjs';

const SMALL = 'small, and a crate of its own costs more building time than it helps anybody to find it';
/** Crates that cover originals from outside the folder their place stands for: [crate, originals, why]. */
const ELSEWHERE = [
  ['agent-codex', ['src/main/agent/handoff'], 'the adapters use it, and it cleans the transcripts of Codex'],
  ['agent-common', ['src/main/shared', 'src/main/utility-process', 'src/main/terminal-links'], 'every adapter is built from them'],
  ['agent-launch', ['src/main/accounts', 'src/main/board-prompts', 'src/main/issue-links', 'src/main/plan-approval', 'src/main/running-work-approval'], 'the crate is what surrounds a start, and each part is small'],
  ['artifact-page', ['src/artifact-viewer'], 'a page of its own, which the renderer shows in a frame'],
  ['artifacts', ['src/artifact-viewer/board-height-reporter.ts'], 'the server puts it into each board, and the page never reads it'],
  ['browser-sessions', ['src/preload/guest-preload.ts', 'src/preload/passkey-conditional-shim.ts'], 'what a page of the pane gets from this crate'],
  ['automations', ['src/main/background-calls', 'src/main/changes-comments', 'src/main/held-messages', 'src/main/stop-script'], 'small, and automations run them'],
  ['boards-github-issues', ['src/main/boards/adapters/github-common', 'src/main/boards/adapters/github-projects'], 'both use the one client.rs'],
  ['config', ['src/main/db', 'src/main/projects/project-paused-tasks.ts'], 'a circle: the manager of the boards uses the open databases, and those use the settings'],
  ['config', ['src/main/platform'], SMALL],
  ['git-worktrees', ['src/main/project-ownership', 'src/main/search/search-core.ts'], SMALL],
  ['ipc-handlers', ['src/main/notifications', 'src/main/ipc'], 'a circle: they use the app of this crate'],
  ['ipc-handlers', ['src/main/i18n'], SMALL],
  ['ipc-task-handlers', ['src/main/fs/directory-move.ts'], SMALL],
  ['markdown', ['src/renderer/utils/markdown-alert-kinds.ts', 'src/renderer/utils/markdown-document-pipeline.ts', 'src/renderer/utils/markdown-document-plugins.ts', 'src/renderer/utils/markdown-paste-html.ts', 'src/renderer/utils/strip-markdown.ts'], 'our own ends of the library, which lie in the original beside the screens'],
  ['pr', ['src/main/git-actions'], 'a circle: the delivery uses its errors, and it uses the links of a pull request'],
  ['pty-lifecycle', ['src/main/pty'], 'what a terminal goes through, over several small folders of the original'],
  ['remote-link', ['src/main/remote'], 'both ends of the one link'],
  ['retrieval-embedder', ['src/main/retrieval'], 'what is embedded is made beside the embedder'],
  ['retrieval-index', ['src/main/shell-pane/shell-pane-service.ts'], SMALL],
  ['retrieval-worker', ['src/main/retrieval'], 'what the worker runs'],
  ['shared-content', ['src/main/artifacts/design-guide-block.ts'], 'the artifacts and the automations both write a guide into a message'],
  ['shared-domain', ['src/main/browser/browser-automation-config.ts', 'src/main/pr/pr-readiness-note.ts'], 'rules over plain data that several subjects ask for'],
  ['ui-artifacts', ['src/renderer/components/language', 'src/renderer/components/onboarding'], SMALL],
  ['ui-backlog', ['src/renderer/components/trello'], 'a circle: the list of the imports uses its dialog, and that uses the backlog'],
  ['ui-backlog', ['src/renderer/components/asana', 'src/renderer/components/icons', 'src/renderer/components/issue-links', 'src/renderer/components/jira'], SMALL],
  ['ui-board', ['src/renderer/components/debug'], SMALL],
  ['ui-board-manager', ['src/renderer/components/dialogs/BoardManagerDialog.tsx'], 'the dialog of this folder lies beside it'],
  ['ui-changes-list', ['src/renderer/components/dictation'], SMALL],
  ['ui-common', ['src/renderer/hooks/useOverlayPhase.ts', 'src/renderer/i18n', 'src/renderer/utils/swimlane-icons.tsx'], SMALL],
  ['ui-completed-tasks', ['src/renderer/components/dialogs/CompletedTasksDialog.tsx'], 'the dialog of this folder lies beside it'],
  ['ui-conversation', ['src/renderer/components/announcements', 'src/renderer/components/layout'], 'a crate that compiles by itself already'],
  ['ui-hooks', ['src/renderer/audio', 'src/renderer/lib'], SMALL],
  ['ui-sidebar', ['src/renderer/i18n'], SMALL],
  ['ui-task-detail', ['src/renderer/components/dialogs/git', 'src/renderer/components/linear'], SMALL],
  ['ui-terminal', ['src/renderer/components/monitor', 'src/renderer/components/shared', 'src/renderer/components/shell-pane'], 'a crate that compiles by itself already'],
  ['ui-utils-text', ['src/renderer/addons/fit-addon.ts'], SMALL],
  ['window-api', ['src/preload'], 'both sides of a window use it, the page and the core'],
  ['ui-workflows', ['src/renderer/components/search', 'src/renderer/components/updates'], SMALL],
];
/** Crates whose place says no more than a folder that holds many parts, so the check would allow them everything below it. */
const WIDE = {
  'artifact-page': 'the page that shows an artifact, which 0.74.0 has beside its renderer',
  startup: 'the order of a start, which lies in single files of src/main',
  'ui-app': 'the root of the page, and hooks that would be a circle in renderer/hooks',
  'ui-common': 'what many screens use, which lies right in src/renderer/components, and what would be a circle in the backlog',
};

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const originals = new Set(execFileSync('git', ['-C', root, 'ls-files', '-z', '--', 'src', 'packages'], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 })
  .split('\0').filter((file) => /\.(ts|tsx|js|mjs|cjs)$/.test(file) && !file.endsWith('.d.ts')));
const metadata = JSON.parse(execFileSync('cargo', ['metadata', '--no-deps', '--format-version', '1', '--offline'], { cwd: root, encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }));

const done = new Map();
const partial = new Map();
const open = [];
const problems = [];
for (const { name, metadata: packageMetadata } of metadata.packages) {
  const port = packageMetadata?.port;
  if (!port) continue;
  for (const key of Object.keys(port)) if (!['sources', 'partial', 'open'].includes(key)) problems.push(`${name}: unknown key "${key}" under [package.metadata.port]`);
  for (const source of port.sources ?? []) {
    if (!originals.has(source)) problems.push(`${name}: ${source} is not an original`);
    else if (done.has(source)) problems.push(`${source} is claimed by both ${done.get(source)} and ${name}`);
    else done.set(source, name);
  }
  for (const entry of port.open ?? []) {
    if (!entry.name || !originals.has(entry.from)) problems.push(`${name}: an open entry needs a name and the original it comes from (${entry.name ?? 'no name'}, ${entry.from ?? 'no file'})`);
    else open.push({ ...entry, crate: name });
  }
  for (const entry of port.partial ?? []) {
    if (!originals.has(entry.path)) problems.push(`${name}: ${entry.path} is not an original`);
    else if (!entry.left) problems.push(`${name}: say what is left of ${entry.path}`);
    else partial.set(entry.path, [...(partial.get(entry.path) ?? []), `${name}: ${entry.left}`]);
  }
}
for (const source of partial.keys()) if (done.has(source)) problems.push(`${source} is both finished in ${done.get(source)} and partial in ${partial.get(source).join(', ')}`);

const leftIndex = process.argv.indexOf('--left');
if (process.argv.includes('--open')) {
  for (const { crate, name, from } of open) console.log(`${crate} needs ${name} from ${from}${done.has(from) ? `, now in ${done.get(from)}` : ', not on main yet'}`);
  console.log(`${open.length} open`);
} else if (leftIndex !== -1) {
  const folder = (process.argv[leftIndex + 1] ?? 'src').replaceAll('\\', '/').replace(/\/$/, '');
  for (const file of originals) {
    if (done.has(file) || !(file === folder || file.startsWith(`${folder}/`))) continue;
    console.log(partial.has(file) ? `${file}  (partial, ${partial.get(file).join('; ')})` : file);
  }
} else {
  const areas = new Map();
  for (const file of originals) {
    const area = file.split('/').slice(0, 3).join('/').replace(/\/[^/]*\.[^/]*$/, '');
    const row = areas.get(area) ?? { files: 0, lines: 0, doneLines: 0, partialFiles: 0 };
    const lines = fs.readFileSync(path.join(root, file), 'utf8').split('\n').length;
    row.files += 1;
    row.lines += lines;
    if (done.has(file)) row.doneLines += lines;
    if (partial.has(file)) row.partialFiles += 1;
    areas.set(area, row);
  }
  const sum = (key) => [...areas.values()].reduce((total, row) => total + row[key], 0);
  if (!process.argv.includes('--check')) {
    for (const [area, row] of [...areas].sort(([, left], [, right]) => right.lines - left.lines)) {
      const note = row.partialFiles > 0 ? `  ${row.partialFiles} partial` : '';
      console.log(`${`${Math.floor(row.doneLines / row.lines * 100)}%`.padStart(4)}  ${String(row.lines).padStart(7)} lines  ${area}${note}`);
    }
  }
  console.log(`covered ${sum('doneLines')} of ${sum('lines')} lines (${(sum('doneLines') / sum('lines') * 100).toFixed(2)}%), ${done.size} of ${originals.size} files, ${partial.size} partial`);
}
if (process.argv.includes('--check')) {
  const full = (name) => `kangentic-${name}`;
  const crates = metadata.packages.map(({ name, manifest_path: manifest, metadata: own, dependencies }) => ({
    name, place: path.relative(root, path.dirname(manifest)).replaceAll('\\', '/'), dependencies,
    sources: [...(own?.port?.sources ?? []), ...(own?.port?.partial ?? []).map((entry) => entry.path)],
  }));
  problems.push(...misplaced(crates, originals, {
    exceptions: Object.fromEntries(ELSEWHERE.flatMap(([name, places, why]) => places.map((place) => [`${full(name)} ${place}`, why]))),
    wide: Object.fromEntries(Object.entries(WIDE).map(([name, why]) => [full(name), why])),
  }));
  const files = execFileSync('git', ['-C', root, 'ls-files', '-z', '--', 'crates'], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 }).split('\0').filter(Boolean);
  problems.push(...strays(files, crates), ...nested(crates));
  problems.push(...needsTheApp(crates, { helpers: [full('shared-domain'), full('shared-types')], forTests: [full('page-counters'), full('port-fixtures'), full('speed-kit')] }));
}
if (problems.length > 0) {
  console.error(problems.map((problem) => `port-coverage: ${problem}`).join('\n'));
  process.exit(1);
}
