// The license texts of what others wrote. Two files are written from the lists here:
//
//   node scripts/port-licenses.mjs --notices <file>   for a package of the port
//   node scripts/port-notices.mjs --repo              THIRD_PARTY_NOTICES, for what lies in this repo
//
// A package has the crates that cargo links into the window, the page, the artifact viewer and the hook program, the
// npm packages whose code or data was ported, and the libraries shipped as they are. The repo has the ported parts,
// marks, fonts and recordings, and none of the libraries that cargo and npm fetch.
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const PAGE = 'wasm32-unknown-unknown';

/** The programs in a package, and what they are built for. `null` is the computer that builds. */
const PROGRAMS = [
  { name: 'kangentic-app', target: null },
  { name: 'kangentic-agent-core', target: null },
  { name: 'kangentic-app', target: PAGE },
  { name: 'kangentic-artifact-viewer', target: PAGE },
];

const LIBRARIES = 'crates/libraries';
const PIPELINE = `${LIBRARIES}/markdown/src/markdown_document_pipeline`;
const MARKDOWN = `${LIBRARIES}/markdown/src`;
const COMMON = 'crates/main/agent/common/src';

/** npm packages that a crate names as the source of its code, icons, styles or tables, and where that is. */
export const PORTED = {
  '@dnd-kit/core': [`${LIBRARIES}/drag`],
  '@dnd-kit/sortable': [`${LIBRARIES}/drag`],
  '@dnd-kit/utilities': [`${LIBRARIES}/drag`],
  '@messageformat/parser': ['crates/shared/i18n/src/icu_message.rs'],
  '@modelcontextprotocol/sdk': [`${LIBRARIES}/mcp-server`],
  '@tanstack/virtual-core': [`${LIBRARIES}/virtual-list`, 'crates/renderer/components/terminal/panes/src/event_rows.rs'],
  '@xterm/addon-search': [`${LIBRARIES}/terminal-view`],
  '@xterm/addon-unicode11': ['crates/shared/domain/src/terminal/width.rs'],
  '@xterm/addon-webgl': [`${LIBRARIES}/terminal-view`],
  '@xterm/xterm': [`${LIBRARIES}/terminal-view`],
  '@xyflow/react': [`${LIBRARIES}/flow-canvas`],
  '@xyflow/system': [`${LIBRARIES}/flow-canvas`],
  'brace-expansion': [`${LIBRARIES}/glob`],
  'camera-controls': [`${LIBRARIES}/graph-view`],
  classcat: [`${LIBRARIES}/flow-canvas`],
  'content-type': [`${LIBRARIES}/mcp-server/src/refusal.rs`],
  'd3-interpolate': [`${LIBRARIES}/flow-canvas`],
  'd3-shape': [`${LIBRARIES}/charts`],
  'github-slugger': [`${PIPELINE}/slug.rs`],
  'hast-util-raw': [`${PIPELINE}/raw_html.rs`],
  'hast-util-sanitize': [`${PIPELINE}/sanitize.rs`],
  'hast-util-to-parse5': [`${PIPELINE}/properties.rs`],
  'hast-util-to-string': [`${PIPELINE}/tree.rs`],
  hastscript: [PIPELINE],
  isexe: [`${COMMON}/files/system.rs`],
  'lucide-react': ['crates/renderer/kit/src/icon', 'crates/renderer/utils/text/assets', 'crates/main/agent/launch/src/board_prompts/icon_names.json', 'src/main/board-prompts/icon-names.json'],
  'mdast-util-gfm-autolink-literal': [`${MARKDOWN}/markdown_autolinks.rs`],
  'mdast-util-to-hast': [`${MARKDOWN}/markdown_nodes.rs`],
  micromark: ['crates/main/artifacts/src/originals/markdown.rs'],
  'micromark-extension-gfm-autolink-literal': [`${MARKDOWN}/markdown_autolinks.rs`],
  minimatch: [`${LIBRARIES}/glob`],
  'monaco-editor': [`${LIBRARIES}/diff-editor`],
  pixelmatch: [`${LIBRARIES}/pixelmatch`],
  'property-information': [`${PIPELINE}/properties.rs`],
  'react-colorful': [`${LIBRARIES}/color-picker`],
  'react-markdown': [MARKDOWN, 'crates/renderer/components/common/src/markdown_renderer.rs'],
  recharts: [`${LIBRARIES}/charts`],
  'rehype-slug': [`${PIPELINE}/slug.rs`],
  'remove-markdown': [`${MARKDOWN}/strip_markdown.rs`],
  tailwindcss: ['crates/renderer/kit/styles'],
  three: [`${LIBRARIES}/graph-view`],
  'trim-lines': [`${MARKDOWN}/markdown_nodes.rs`],
  turndown: [`${MARKDOWN}/markdown_paste_html.rs`],
  'turndown-plugin-gfm': [`${MARKDOWN}/markdown_paste_html.rs`],
  which: [`${COMMON}/agent/which.rs`],
};

/** The npm packages with the shipped libraries, in the version whose texts are in `HERE`. A newer one needs its texts read again. */
const TEXTS_ARE_OF = { 'node-pty': '1.2.0-beta.19', 'onnxruntime-node': '1.30.0', 'sherpa-onnx-node': '2.0.4' };

/** Texts that are in this repo: of the shipped libraries, whose packages have none, and of ported parts. */
const HERE = [
  { name: 'onnxruntime 1.30.0 and 1.28.2', files: ['crates/app/installer/notices/onnxruntime-LICENSE.txt', 'crates/app/installer/notices/onnxruntime-ThirdPartyNotices.txt'] },
  { name: 'DirectML 1.15.4', files: ['crates/app/installer/notices/directml-LICENSE.txt', 'crates/app/installer/notices/directml-ThirdPartyNotices.txt'], on: 'win32' },
  { name: 'sherpa-onnx 2.0.4', files: ['crates/app/installer/notices/sherpa-onnx-LICENSE.txt'] },
  { name: 'Microsoft Edge WebView2 loader', files: ['crates/app/installer/notices/webview2-LICENSE.txt'], on: 'win32' },
  { name: 'Windows console (OpenConsole and conpty.dll) 1.25.260303002', files: ['crates/app/installer/notices/windows-console-LICENSE.txt', 'crates/app/installer/notices/windows-console-ThirdPartyNotices.txt'], on: 'win32' },
];

/**
 * Ported parts, marks and fonts that no npm package here has the text of. They are in the repo and in a package.
 *
 * The repositories of the two Unicode projects have no license file. Their tables came through monaco-editor, so the
 * texts are the ones it hands them on with. Its other notices are read with its package.
 */
export const PORTED_WITHOUT_PACKAGE = [
  { name: '@xterm/addon-serialize and @xterm/headless (MIT), whose packages have no text. It is that of xterm.js, where they are from', at: ['crates/main/pty/output/src/buffer'], npm: '@xterm/xterm' },
  { name: 'Codicons', at: [`${LIBRARIES}/diff-editor/src/page/codicon.ttf`], files: [`${LIBRARIES}/diff-editor/src/page/codicon-LICENSE.txt`] },
  { name: 'collapse-whitespace (MIT)', at: [`${MARKDOWN}/markdown_paste_html.rs`], files: ['crates/app/installer/notices/collapse-whitespace-LICENSE.txt'] },
  { name: 'lobe-icons (MIT)', at: ['crates/renderer/components/common/src/marks/data.rs', 'src/renderer/components/agent-marks.ts', 'src/renderer/components/artifact-platform-marks.ts'], files: ['crates/app/installer/notices/lobe-icons-LICENSE.txt'] },
  { name: 'Simple Icons (CC0-1.0)', at: ['crates/renderer/components/common/src/marks/data.rs', 'src/renderer/components/agent-marks.ts', 'src/renderer/components/artifact-platform-marks.ts'], files: ['crates/app/installer/notices/simple-icons-LICENSE.txt'] },
  { name: 'unicode-utils, by Alex Dima (MIT, says its package.json), a table of monaco-editor. https://github.com/alexdima/unicode-utils', at: [`${LIBRARIES}/diff-editor/src/view/graphemes/table.rs`], files: [`${LIBRARIES}/diff-editor/LICENSE-monaco.txt`] },
  { name: 'vscode-unicode-data, a table of monaco-editor. https://github.com/hediet/vscode-unicode-data', at: [`${LIBRARIES}/diff-editor/src/view/unusual.rs`], files: [`${LIBRARIES}/diff-editor/LICENSE-monaco.txt`] },
];

const RECORDINGS = 'tests/captures/fixtures/demo';

/** What lies in the repo and in no package: what a build of the Electron app, a test or the web demo reads. */
export const REPO_ONLY = [
  { name: 'node-pty (MIT), its spawn-helper.cc with a block of our own', at: ['build/spawn-helper/spawn-helper.c'], npm: 'node-pty' },
  { name: 'Noto Sans KR (OFL-1.1), cut to a few characters', at: ['demo/fonts'], files: ['demo/fonts/LICENSE-noto-sans-kr.txt'] },
  { name: 'Noto Sans SC (OFL-1.1), cut to a few characters', at: ['demo/fonts'], files: ['demo/fonts/LICENSE-noto-sans-sc.txt'] },
  { name: 'Noto Sans Math (OFL-1.1), cut to a few characters', at: ['demo/fonts'], files: ['demo/fonts/LICENSE-noto-sans-math.txt'] },
  { name: 'Noto Sans Symbols (OFL-1.1), cut to a few characters', at: ['demo/fonts'], files: ['demo/fonts/LICENSE-noto-sans-symbols.txt'] },
  { name: 'Noto Sans Symbols 2 (OFL-1.1), cut to a few characters', at: ['demo/fonts'], files: ['demo/fonts/LICENSE-noto-sans-symbols-2.txt'] },
  { name: 'Aider 0.86.2 (Apache-2.0), parts of its sample chat with one folder name changed. Its license names no holder. https://github.com/Aider-AI/aider', at: ['tests/fixtures/aider-published-chat-history.md'], files: ['crates/app/installer/notices/apache-2.0-LICENSE.txt'] },
  { name: 'Grok Build (Apache-2.0), examples after its docs. Copyright 2023-2026 SpaceXAI. https://github.com/xai-org/grok-build', at: ['tests/fixtures/grok-hooks'], files: ['crates/app/installer/notices/apache-2.0-LICENSE.txt'] },
  { name: 'Online Boutique (Apache-2.0), excerpts in recordings of agents that changed it. Copyright 2018 Google LLC. https://github.com/GoogleCloudPlatform/microservices-demo', at: [RECORDINGS], files: ['crates/app/installer/notices/apache-2.0-LICENSE.txt'] },
  { name: 'Spring PetClinic (Apache-2.0), excerpts in recordings of agents that changed it. Copyright 2012-2025 the original author or authors. https://github.com/spring-projects/spring-petclinic', at: [RECORDINGS], files: ['crates/app/installer/notices/apache-2.0-LICENSE.txt'] },
  { name: 'Redis, excerpts in recordings of agents that changed it. https://github.com/redis/redis', at: [RECORDINGS], text: 'Copyright (c) 2009-Present, Redis Ltd.\nAll rights reserved.\n\nLicensed under your choice of (a) the Redis Source Available License 2.0\n(RSALv2); or (b) the Server Side Public License v1 (SSPLv1); or (c) the\nGNU Affero General Public License v3 (AGPLv3).\n\nThis repo takes it under (c). The text is in the file LICENSE beside this one.' },
  { name: 'Kimi Code 2.4.1 (MIT), two of its sample sessions. https://github.com/MoonshotAI/kimi-code', at: ['tests/fixtures/kimi-upstream-sample-main-wire.jsonl', 'tests/fixtures/kimi-upstream-sample-compaction-wire.jsonl'], files: ['crates/app/installer/notices/kimi-code-LICENSE.txt'] },
  { name: 'python-docx (MIT), the empty document it starts from. https://github.com/python-openxml/python-docx', at: ['tests/fixtures/artifact-samples/Launch plan.docx'], files: ['crates/app/installer/notices/python-docx-LICENSE.txt'] },
  { name: 'python-pptx (MIT), the empty slides it starts from. https://github.com/scanny/python-pptx', at: ['tests/fixtures/artifact-samples/Kickoff slides.pptx'], files: ['crates/app/installer/notices/python-pptx-LICENSE.txt'] },
  { name: 'cmd-shim of npm (ISC), the scripts it writes. https://github.com/npm/cmd-shim', at: ['tests/fixtures/npm-shim-fixtures.ts', 'tests/unit/windows-cmd-shim-multiline-prompt.test.ts', 'tests/unit/helpers/shell-argv-probe.ts'], files: ['crates/app/installer/notices/npm-cmd-shim-LICENSE.txt'] },
  { name: '@zkochan/cmd-shim of pnpm (BSD-2-Clause), the scripts it writes. https://github.com/pnpm/cmd-shim', at: ['tests/fixtures/npm-shim-fixtures.ts'], files: ['crates/app/installer/notices/pnpm-cmd-shim-LICENSE.txt'] },
];

/** Notices that a ported file carries and no package has. */
export const IN_SOURCE = [
  { name: 'fdlibm (e_log.c)', at: ['crates/main/retrieval/worker/src/js_math.rs'], text: 'Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.\n\nDeveloped at SunSoft, a Sun Microsystems, Inc. business. Permission to use, copy, modify, and distribute this software is freely granted, provided that this notice is preserved.' },
];

const IS_TEXT = /^(licen[cs]e|copying|notice|third-?party-?notices?|unlicense|copyright)([-._].*)?$/i;
const IS_SOURCE = /\.(rs|c|h|py|html)$/i;
/** Folders of a crate that are in no program. `src` is none of them: some keep the license of a copied part there. */
const SKIPPED = new Set(['tests', 'test', 'benches', 'examples', 'docs', 'doc', '.github', 'target']);

/** The license files of a crate, those of the C code inside it included. */
export function textsOf(folder, depth = 3) {
  const entries = fs.readdirSync(folder, { withFileTypes: true }).sort((one, other) => (one.name < other.name ? -1 : 1));
  const files = entries.filter((entry) => entry.isFile() && IS_TEXT.test(entry.name) && !IS_SOURCE.test(entry.name));
  const texts = files.map((entry) => path.join(folder, entry.name));
  // Some keep them all in `LICENSES/`, under the names of the licenses.
  for (const entry of entries.filter((entry) => entry.isDirectory())) {
    const inside = path.join(folder, entry.name);
    if (/^licenses?$/i.test(entry.name)) {
      texts.push(...fs.readdirSync(inside, { withFileTypes: true }).filter((file) => file.isFile() && !IS_SOURCE.test(file.name)).map((file) => path.join(inside, file.name)));
    } else if (depth > 0 && !SKIPPED.has(entry.name.toLowerCase())) {
      texts.push(...textsOf(inside, depth - 1));
    }
  }
  return texts;
}

/** Every package a program links, itself included. What only builds or tests it is not in the program. */
export function linked({ packages, resolve }, program) {
  const nodes = new Map(resolve.nodes.map((node) => [node.id, node]));
  const waiting = [packages.find((entry) => entry.name === program && !entry.source).id];
  const found = new Set(waiting);
  while (waiting.length > 0) {
    for (const dependency of nodes.get(waiting.pop()).deps) {
      if (!found.has(dependency.pkg) && dependency.dep_kinds.some(({ kind }) => kind === null)) {
        found.add(dependency.pkg);
        waiting.push(dependency.pkg);
      }
    }
  }
  return packages.filter((entry) => found.has(entry.id));
}

function metadata(checkout, target) {
  const host = /host: (\S+)/.exec(execFileSync('rustc', ['-vV'], { cwd: checkout, encoding: 'utf8' }))[1];
  const answer = execFileSync('cargo', ['metadata', '--format-version', '1', '--filter-platform', target ?? host], { cwd: checkout, encoding: 'utf8', maxBuffer: 1 << 28, stdio: ['ignore', 'pipe', 'inherit'] });
  return JSON.parse(answer);
}

/** A worktree has no `node_modules` of its own, and stands inside the checkout that has. */
function npmFolder(checkout, name) {
  for (let above = checkout; ; above = path.dirname(above)) {
    const folder = path.join(above, 'node_modules', name);
    if (fs.existsSync(path.join(folder, 'package.json'))) return folder;
    if (path.dirname(above) === above) throw new Error(`node_modules/${name} is missing. Run npm install in the main checkout.`);
  }
}

const read = (file) => fs.readFileSync(file, 'utf8').replaceAll('\r\n', '\n').replace(/^\uFEFF/, '').trim();

const OF_A_PACKAGE = 'This program holds code, data and libraries of others. Each part names them, and then their license.';
const OF_THE_REPO = `This repository holds code, data, marks and fonts of others. Each part names them and where they are, and then
their license. Libraries that cargo and npm fetch are not in it.

Written by \`node scripts/port-notices.mjs --repo\`. Do not edit.`;

/** One part for each text, headed by all that have it. */
export function document(entries, about = OF_A_PACKAGE) {
  const byText = new Map();
  for (const { name, text } of entries) byText.set(text, [...(byText.get(text) ?? []), name]);
  const parts = [...byText].map(([text, names]) => `${'='.repeat(80)}\n${[...new Set(names)].join('\n')}\n${'-'.repeat(80)}\n${text}\n`);
  return `${about}\n\n${parts.join('\n')}`;
}

/** The texts of an entry that says where they are. */
const textsFor = (checkout, { files, npm, text }) => (text ? [text] : (files?.map((file) => path.join(checkout, file)) ?? textsOf(npmFolder(checkout, npm), 0)).map(read));

/** The texts of the ported parts. `headed` gives a part its name from what it is and where it is. */
function portedEntries(checkout, headed) {
  const entries = Object.entries(PORTED).flatMap(([name, at]) => {
    const folder = npmFolder(checkout, name);
    const { version, license } = JSON.parse(fs.readFileSync(path.join(folder, 'package.json'), 'utf8'));
    const texts = textsOf(folder, 0);
    if (texts.length === 0) throw new Error(`${name} has no license file`);
    return texts.map((text) => ({ name: headed(`${name} ${version} (${license})`, at), text: read(text) }));
  });
  for (const entry of [...PORTED_WITHOUT_PACKAGE, ...IN_SOURCE]) entries.push(...textsFor(checkout, entry).map((text) => ({ name: headed(entry.name, entry.at), text })));
  return entries;
}

/** `THIRD_PARTY_NOTICES`, the same on every system. */
export function repoNotices(checkout) {
  const headed = (name, at) => [name, ...at.map((place) => `    ${place}`)].join('\n');
  const entries = portedEntries(checkout, headed);
  for (const entry of REPO_ONLY) entries.push(...textsFor(checkout, entry).map((text) => ({ name: headed(entry.name, entry.at), text })));
  return document(entries, OF_THE_REPO);
}

export function writeNotices(checkout, file) {
  const crates = new Map();
  for (const target of new Set(PROGRAMS.map((program) => program.target))) {
    const about = metadata(checkout, target);
    for (const program of PROGRAMS.filter((program) => program.target === target)) {
      for (const entry of linked(about, program.name)) if (entry.source) crates.set(entry.id, entry);
    }
  }
  const entries = [];
  const without = [];
  for (const entry of [...crates.values()].sort((one, other) => (one.name < other.name ? -1 : 1))) {
    const name = `${entry.name} ${entry.version} (${entry.license})`;
    const texts = textsOf(path.dirname(entry.manifest_path));
    if (texts.length === 0) {
      without.push(name);
      // The text itself is there through others that have the same license.
      entries.push({ name, text: `By ${entry.authors.join(', ') || 'its authors'}. ${entry.repository ?? ''}\nThe package has no license file. It is under ${entry.license}.` });
    }
    for (const text of texts) entries.push({ name, text: read(text) });
  }
  entries.push(...portedEntries(checkout, (name) => name));
  for (const [name, version] of Object.entries(TEXTS_ARE_OF)) {
    const shipped = JSON.parse(fs.readFileSync(path.join(npmFolder(checkout, name), 'package.json'), 'utf8')).version;
    if (shipped !== version) throw new Error(`${name} is ${shipped}, and crates/app/installer/notices has the texts of ${version}`);
  }
  for (const { name, files, on } of HERE) {
    if (on && on !== process.platform) continue;
    for (const text of files) entries.push({ name, text: read(path.join(checkout, text)) });
  }
  fs.mkdirSync(path.dirname(path.resolve(file)), { recursive: true });
  fs.writeFileSync(file, document(entries));
  return { crates: crates.size, without };
}

if (process.argv[1] && path.resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  if (process.argv[2] !== '--repo') throw new Error('say --repo. The notices of a package come from port-licenses.mjs');
  const checkout = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
  fs.writeFileSync(path.join(checkout, 'THIRD_PARTY_NOTICES'), repoNotices(checkout));
}
