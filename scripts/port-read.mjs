// Copies originals without their comments, so reading them costs about half. Comments are 43% of src/,
// and 72% of src/shared/types.ts.
//
//   node scripts/port-read.mjs <out folder> <file or folder>...
//
// Give it a folder in your scratchpad. The code is copied token for token, so the copy behaves like the
// original. It prints each copy with its size, and the rules that protect these files, which are not
// loaded by themselves when you read a copy. A rule about the old build, its tests or its docs is left out.
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath, pathToFileURL } from 'node:url';

const require = createRequire(import.meta.url);
const typescript = require('typescript');
const { collectRuleFiles, parsePathGlobs } = require('./lib/claude-rules');

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const CODE = /\.(tsx?|mts|cts)$/;
// What these protect does not exist in the port: Vite, the web demo, the bundler, npm, CI and the docs.
const OLD_CODE_ONLY = new Set(['hmr-patterns', 'web-demo-parity', 'esbuild-cjs-imports', 'dependency-block-parity',
  'dev-tooling-build-exclusion', 'docs-stay-in-sync', 'external-scripts-parity', 'release-gates-fail-loudly',
  'protocol-release-parity', 'test-value', 'ipc-7-layer-parity', 'shared-domain-folders', 'scratch-probes',
  'skill-authoring', 'cross-platform-parity', 'board-adapter-coverage']);

/** The same code with no comments, no trailing spaces outside text, and no empty lines between statements. */
export function withoutComments(text, isJsx) {
  const file = typescript.createSourceFile(isJsx ? 'a.tsx' : 'a.ts', text, typescript.ScriptTarget.Latest, true,
    isJsx ? typescript.ScriptKind.TSX : typescript.ScriptKind.TS);
  const kinds = typescript.SyntaxKind;
  const out = [];
  let end = 0;
  const visit = (node) => {
    if (node.kind >= kinds.FirstJSDocNode && node.kind <= kinds.LastJSDocNode) return;
    const children = node.getChildren(file);
    if (children.length > 0) return children.forEach(visit);
    if (node.kind === kinds.JsxText) {
      out.push(text.slice(node.getFullStart(), node.getEnd()));
    } else {
      // Between two tokens there is only white space and comments. Keep one line break, or the indent.
      const start = node.getStart(file);
      const gap = text.slice(end, start);
      const afterLastBreak = gap.slice(gap.lastIndexOf('\n') + 1);
      const indent = /^[ \t]*/.exec(afterLastBreak)[0];
      out.push(gap.includes('\n') ? `\n${indent}` : /\s|\/\*/.test(gap) ? ' ' : '', text.slice(start, node.getEnd()));
    }
    end = node.getEnd();
  };
  visit(file);
  return `${out.join('').replace(/^\s+/, '').trimEnd()}\n`;
}

function globMatches(glob, file) {
  const pattern = glob.replace(/[.+^${}()[\]\\]/g, '\\$&').replace(/\*\*/g, '\u0000').replace(/\*/g, '[^/]*').replace(/\u0000/g, '.*');
  return new RegExp(`^${pattern}$`).test(file);
}

function listFiles(target) {
  if (!fs.statSync(target).isDirectory()) return [target];
  return fs.readdirSync(target, { withFileTypes: true }).flatMap((entry) => listFiles(path.join(target, entry.name)));
}

function main([outFolder, ...targets]) {
  if (!outFolder || targets.length === 0) {
    console.error('usage: node scripts/port-read.mjs <out folder> <file or folder>...');
    process.exit(1);
  }
  const out = path.resolve(outFolder);
  if (out === root || (out.startsWith(root + path.sep) && !out.startsWith(path.join(root, '.kangentic') + path.sep))) {
    console.error('port-read: give it a folder outside the repo, such as one in your scratchpad');
    process.exit(1);
  }
  const files = [...new Set(targets.flatMap((target) => listFiles(path.resolve(root, target))))];
  let before = 0;
  let after = 0;
  const relativeFiles = [];
  for (const file of files) {
    const relative = path.relative(root, file).split(path.sep).join('/');
    const text = fs.readFileSync(file, 'utf8').replace(/\r\n/g, '\n');
    const copy = CODE.test(file) ? withoutComments(text, /x$/.test(file)) : text;
    const destination = path.join(out, relative);
    fs.mkdirSync(path.dirname(destination), { recursive: true });
    fs.writeFileSync(destination, copy);
    before += text.length;
    after += copy.length;
    relativeFiles.push(relative);
    console.log(`${String(Math.round(copy.length / 3500)).padStart(4)}k tokens ${String(copy.split('\n').length - 1).padStart(6)} lines  ${destination.split(path.sep).join('/')}`);
  }
  console.log(`\n${files.length} files, about ${Math.round(after / 3500)}k tokens instead of ${Math.round(before / 3500)}k`);
  const rules = collectRuleFiles(path.join(root, '.claude', 'rules'))
    .filter(({ name }) => !OLD_CODE_ONLY.has(name.replace(/\.md$/, '')))
    .filter(({ source }) => parsePathGlobs(source).some((glob) => relativeFiles.some((file) => globMatches(glob, file))));
  if (rules.length > 0) {
    console.log('\nRules that protect these files. Read the ones about behavior your crate has, up to "## Enforcement":');
    for (const { relativePath, source } of rules) {
      const body = source.split(/\n## Enforcement/)[0];
      console.log(`${String(Math.round(body.length / 3500)).padStart(4)}k tokens ${String(body.split('\n').length).padStart(6)} lines  .claude/rules/${relativePath}`);
    }
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main(process.argv.slice(2));
