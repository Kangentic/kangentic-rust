// Writes src/icon/data.rs: every lucide icon the original's screens import by name, as plain data.
//
//   node crates/renderer/kit/fixtures/icons.mjs
//
// JavaScript, because the icons' source here is the JavaScript library the original uses.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const crateFolder = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const root = path.resolve(crateFolder, '..', '..', '..');
const library = path.join(root, 'node_modules', 'lucide-react');

const names = new Set();
for (const entry of fs.readdirSync(path.join(root, 'src', 'renderer'), { recursive: true, withFileTypes: true })) {
  if (!entry.isFile() || !/\.tsx?$/.test(entry.name)) continue;
  const text = fs.readFileSync(path.join(entry.parentPath, entry.name), 'utf8');
  for (const [, typeOnly, list] of text.matchAll(/import\s+(type\s+)?\{([^}]*)\}\s*from\s*'lucide-react'/g)) {
    if (typeOnly) continue;
    for (const item of list.split(',').map((part) => part.trim()).filter(Boolean)) {
      if (!item.startsWith('type ')) names.add(item.split(/\s+as\s+/)[0]);
    }
  }
}
for (const notAnIcon of ['LucideIcon', 'LucideProps', 'icons']) names.delete(notAnIcon);

// The library's index says which file holds each name, old names included.
const fileOf = new Map();
const index = fs.readFileSync(path.join(library, 'dist', 'esm', 'lucide-react.mjs'), 'utf8');
for (const [, list, file] of index.matchAll(/export \{([^}]*)\} from '\.\/(icons\/[^']+)'/g)) {
  for (const item of list.split(',')) fileOf.set(item.trim().split(/\s+as\s+/).at(-1), file);
}

const constant = (name) => name.replace(/([a-z0-9])([A-Z])/g, '$1_$2').replace(/([A-Z])([A-Z][a-z])/g, '$1_$2').replace(/([a-zA-Z])(\d)/g, '$1_$2').toUpperCase();
const escape = (text) => String(text).replaceAll('&', '&amp;').replaceAll('"', '&quot;');
const shape = ([tag, attributes]) =>
  `<${tag}${Object.entries(attributes).filter(([name]) => name !== 'key').map(([name, value]) => ` ${name}="${escape(value)}"`).join('')}/>`;

const icons = [];
for (const name of [...names].sort()) {
  const file = fileOf.get(name);
  if (!file) throw new Error(`lucide-react has no icon named ${name}`);
  const { __iconData: data } = await import(pathToFileURL(path.join(library, 'dist', 'esm', file)).href);
  if (data.node.some((child) => child[2])) throw new Error(`${name} has shapes inside a shape`);
  if (data.size !== 24) throw new Error(`${name} is not 24 wide`);
  icons.push({
    name: constant(name),
    classes: [data.name, ...(data.aliases ?? [])].map((alias) => `lucide-${alias}`).join(' '),
    shapes: data.node.map(shape).join(''),
  });
}

const { version } = JSON.parse(fs.readFileSync(path.join(library, 'package.json'), 'utf8'));
const lines = icons.map(({ name, classes, shapes }) => `pub const ${name}: IconData = IconData::new("${classes}", r#"${shapes}"#);`);
fs.writeFileSync(
  path.join(crateFolder, 'src', 'icon', 'data.rs'),
  `// Written by fixtures/icons.mjs from lucide ${version}. Do not edit.\n//\n// lucide is under the ISC license, and parts of it come from Feather under the MIT license. Both texts are\n// in LICENSE-lucide.\n\nuse super::IconData;\n\n${lines.join('\n')}\n`,
);
fs.copyFileSync(path.join(library, 'LICENSE'), path.join(crateFolder, 'src', 'icon', 'LICENSE-lucide'));
console.log(`${icons.length} icons`);
