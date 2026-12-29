// The crates of this repo with their Rust files, and that text without what is no code. The check that had this file is
// `cargo tools safety` now. These readers stay under the old name because scripts that are still JavaScript load them, and go with them.
import fs from 'node:fs';
import path from 'node:path';
import { isEntrypoint } from './lib/is-entrypoint.mjs';

/** The same text with comments, strings and characters blanked, so every offset still fits. */
export function blank(text) {
  const token = /\/\/[^\n]*|\/\*|(?<!\w)(?:br|cr|r)(#*)"|(?:(?<!\w)[bc])?"|'(?:\\(?:u\{[^}]*\}|x[0-9a-fA-F]{2}|.)|[^\\'\n])'/g;
  let result = '';
  let position = 0;
  const cover = (end) => {
    result += text.slice(position, end).replace(/[^\n]/g, ' ');
    position = end;
  };
  for (let match; (token.lastIndex = position, match = token.exec(text));) {
    result += text.slice(position, match.index);
    position = match.index;
    let end = token.lastIndex;
    if (match[0] === '/*') {
      for (let depth = 1; depth > 0 && end < text.length; end += 1) {
        if (text.startsWith('/*', end)) { depth += 1; end += 1; } else if (text.startsWith('*/', end)) { depth -= 1; end += 1; }
      }
    } else if (match[0].endsWith('"')) {
      if (match[1] !== undefined) {
        const close = text.indexOf(`"${match[1]}`, end);
        end = close === -1 ? text.length : close + 1 + match[1].length;
      } else {
        while (end < text.length && text[end] !== '"') end += text[end] === '\\' ? 2 : 1;
        end = Math.min(end + 1, text.length);
      }
    }
    cover(end);
  }
  return result + text.slice(position);
}

/** The port crates a manifest names, and which of them only its tests use. */
export function dependenciesOf(manifest) {
  const [all, always] = [new Set(), new Set()];
  for (const section of manifest.split(/^(?=\[)/m)) {
    for (const [, name] of section.matchAll(/^\s*(kangentic-[\w-]+)\s*[.=]/gm)) {
      all.add(name);
      if (!/^\[(?:target\..*\.)?dev-dependencies/.test(section)) always.add(name);
    }
  }
  return { dependsOn: [...all], onlyInTests: [...all].filter((name) => !always.has(name)) };
}

/** The folder of every crate below `<root>/crates`, as `main/pty/host`. No crate lies inside another. */
export function crateFolders(root, below = '') {
  const inside = fs.readdirSync(path.join(root, 'crates', below), { withFileTypes: true });
  if (below !== '' && inside.some((entry) => entry.name === 'Cargo.toml')) return [below];
  return inside.filter((entry) => entry.isDirectory()).flatMap((entry) => crateFolders(root, path.posix.join(below, entry.name)));
}

/** Every crate under `<root>/crates`. */
export function readCrates(root) {
  const folder = path.join(root, 'crates');
  return crateFolders(root).map((name) => {
    const manifest = fs.readFileSync(path.join(folder, name, 'Cargo.toml'), 'utf8');
    const files = ['src', 'tests', 'benches', 'examples'].flatMap((part) => {
      const inside = path.join(folder, name, part);
      if (!fs.existsSync(inside)) return [];
      return fs.readdirSync(inside, { recursive: true }).filter((file) => file.endsWith('.rs')).map((file) => path.join(inside, file));
    });
    return {
      name: /^\s*name\s*=\s*"([^"]+)"/m.exec(manifest)?.[1] ?? name,
      manifest,
      ...dependenciesOf(manifest),
      files: files.map((file) => ({ file: path.relative(root, file).replaceAll('\\', '/'), text: fs.readFileSync(file, 'utf8') })),
    };
  });
}

// Without this the old command would say nothing and look like a check that passed.
if (isEntrypoint(import.meta.url)) {
  console.error('port-safety: this check is `cargo tools safety` now');
  process.exitCode = 1;
}
