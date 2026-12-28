// Writes assets/icon-catalog.txt and assets/core-icons.txt: the lucide icons a user can pick, one a line, as
// the icon's key, its classes and its shapes with a tab between.
//
//   node crates/renderer/utils/text/fixtures/icons.mjs
//
// JavaScript, because the icons' source here is the JavaScript library the original uses.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const crateFolder = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const library = path.resolve(crateFolder, '..', '..', '..', '..', 'node_modules', 'lucide-react');
const assets = path.join(crateFolder, 'assets');

// The file behind `icons`, which has each icon once, under its present name. `icons` is that module itself, and a
// module's names come sorted.
const index = fs.readFileSync(path.join(library, 'dist', 'esm', 'icons', 'index.mjs'), 'utf8');
const files = [...index.matchAll(/export \{ default as (\w+) \} from '\.\/([^']+)'/g)].map(([, key, file]) => ({ key, file }));
files.sort((left, right) => (left.key < right.key ? -1 : 1));

// CORE_ICONS in src/renderer/utils/icon-registry.ts, in its order.
const core = ['Brush', 'CircleCheckBig', 'Code', 'FlaskConical', 'FolderOpen', 'GitBranch', 'GitCommitHorizontal', 'GitFork', 'Hammer', 'Layers', 'Map', 'Merge', 'SquareTerminal', 'Terminal', 'Zap'];

const escape = (text) => String(text).replaceAll('&', '&amp;').replaceAll('"', '&quot;');
const shape = ([tag, attributes]) =>
  `<${tag}${Object.entries(attributes).filter(([name]) => name !== 'key').map(([name, value]) => ` ${name}="${escape(value)}"`).join('')}/>`;

const lines = new Map();
for (const { key, file } of files) {
  const { __iconData: data } = await import(pathToFileURL(path.join(library, 'dist', 'esm', 'icons', file)).href);
  if (data.size !== 24 || data.node.some((child) => child[2])) throw new Error(`${key} is not a flat 24 by 24 icon`);
  const classes = [data.name, ...(data.aliases ?? [])].map((name) => `lucide-${name}`).join(' ');
  lines.set(key, `${key}\t${classes}\t${data.node.map(shape).join('')}\n`);
}
if (lines.size === 0) throw new Error('lucide-react has no icons where they were');

fs.mkdirSync(assets, { recursive: true });
fs.writeFileSync(path.join(assets, 'icon-catalog.txt'), [...lines.values()].join(''));
fs.writeFileSync(path.join(assets, 'core-icons.txt'), core.map((key) => lines.get(key)).join(''));
fs.copyFileSync(path.join(library, 'LICENSE'), path.join(assets, 'LICENSE-lucide'));
console.log(`${lines.size} icons`);
