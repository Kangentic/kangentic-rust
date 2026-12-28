// Shows what a crate offers, so a task that only calls it does not read its source. `shared-types` alone is
// about 160,000 tokens.
//
// <crate> is the folder of a crate below crates/, as main/git/core.
//   node scripts/port-api.mjs <crate>                       every public name, one line for each file
//   node scripts/port-api.mjs <crate> <Name>...             those definitions, and the methods of a type
//   node scripts/port-api.mjs --from <branch> <crate> ...   the same, from a branch that has not landed
//
// A definition is printed without its comments and attributes, and a function without its body. Open the
// file it names when you need more.
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const LONGEST_VALUE = 400;
const HEADER = /^(pub(?:\s*\([^)]*\))?\s+)?(?:(?:default|async|unsafe|extern(?:\s+"[^"]*")?|const(?=\s+(?:unsafe\s+|async\s+)*fn\b))\s+)*(fn|struct|enum|union|trait|type|const|static|mod|use|impl|macro_rules!)(?![\w])\s*/;

/** The text with comments and the insides of strings blanked, so that brackets can be counted. Same length. */
export function blank(text) {
  const out = text.split('');
  const comments = new Uint8Array(text.length);
  const wipe = (from, to, isComment) => {
    for (let index = from; index < to; index += 1) {
      if (out[index] !== '\n') out[index] = ' ';
      if (isComment) comments[index] = 1;
    }
  };
  let index = 0;
  while (index < text.length) {
    const rest = text.slice(index, index + 2);
    if (rest === '//') {
      const lineEnd = text.indexOf('\n', index);
      const end = lineEnd === -1 ? text.length : lineEnd;
      wipe(index, end, true);
      index = end;
    } else if (rest === '/*') {
      let depth = 1;
      let end = index + 2;
      while (end < text.length && depth > 0) {
        const pair = text.slice(end, end + 2);
        if (pair === '/*') depth += 1;
        if (pair === '*/') depth -= 1;
        end += pair === '/*' || pair === '*/' ? 2 : 1;
      }
      wipe(index, end, true);
      index = end;
    } else if (/[rbc"]/.test(text[index]) && !/\w/.test(text[index - 1] ?? '')) {
      const open = /^(?:[bc]?r(#*)"|[bc]?")/.exec(text.slice(index, index + 40));
      if (!open) { index += 1; continue; }
      const start = index + open[0].length;
      let end = start;
      if (open[1] === undefined) {
        while (end < text.length && text[end] !== '"') end += text[end] === '\\' ? 2 : 1;
        index = end + 1;
      } else {
        const close = text.indexOf(`"${open[1]}`, start);
        end = close === -1 ? text.length : close;
        index = end + 1 + open[1].length;
      }
      wipe(start, Math.min(end, text.length), false);
    } else if (text[index] === '"') {
      let end = index + 1;
      while (end < text.length && text[end] !== '"') end += text[end] === '\\' ? 2 : 1;
      wipe(index + 1, Math.min(end, text.length), false);
      index = end + 1;
    } else if (text[index] === "'") {
      // A character, or a lifetime such as 'a, which has no closing quote.
      const character = /^'(?:\\(?:u\{[^}]*\}|x[0-9a-fA-F]{2}|.)|[^\\'])'/u.exec(text.slice(index, index + 14));
      if (character) wipe(index + 1, index + character[0].length - 1, false);
      index += character ? character[0].length : 1;
    } else {
      index += 1;
    }
  }
  return { code: out.join(''), comments };
}

function closing(code, open) {
  let depth = 0;
  for (let index = open; index < code.length; index += 1) {
    if ('([{'.includes(code[index])) depth += 1;
    if (')]}'.includes(code[index])) depth -= 1;
    if (depth === 0) return index;
  }
  return code.length - 1;
}

/** Where an item ends: its `;`, or for one with a body, the bracket that closes it. */
function itemEnd(code, from, limit, hasBody) {
  for (let index = from; index < limit; index += 1) {
    if (code[index] === ';') return { end: index + 1, body: -1 };
    if (code[index] === '{' && hasBody) return { end: closing(code, index) + 1, body: index };
    if ('([{'.includes(code[index])) index = closing(code, index);
  }
  return { end: limit, body: -1 };
}

/** The public items of one file: kind, name, the type a method belongs to, and where the text is. */
export function publicItems(text) {
  const { code, comments } = blank(text);
  const items = [];
  const walk = (from, limit, owner, everythingIsPublic) => {
    let index = from;
    while (index < limit) {
      if (/[\s;,]/.test(code[index])) { index += 1; continue; }
      if (code[index] === '#') {
        const open = code.indexOf('[', index);
        if (open === -1) return;
        index = closing(code, open) + 1;
        continue;
      }
      const header = HEADER.exec(code.slice(index, Math.min(limit, index + 200)));
      const macro = header ? null : /^([\w:]+)!\s*\w*\s*(?=[({[])/.exec(code.slice(index, Math.min(limit, index + 200)));
      if (macro) {
        const open = index + macro[0].length;
        const end = closing(code, open);
        if (code[open] === '{' && /\bpub\s/.test(code.slice(open, end))) walk(open + 1, end, owner, false);
        index = end + 1;
        continue;
      }
      if (!header) {
        // Not an item this reader knows. Go to the next line, over any bracket.
        const lineEnd = code.indexOf('\n', index);
        const open = code.slice(index, lineEnd === -1 ? limit : lineEnd).search(/[({[]/);
        index = open === -1 ? (lineEnd === -1 ? limit : lineEnd + 1) : closing(code, index + open) + 1;
        continue;
      }
      const [whole, visibility = '', kind] = header;
      const isPublic = everythingIsPublic || /^pub\s*$/.test(visibility);
      const nameAt = index + whole.length;
      const hasBody = !['const', 'static', 'type', 'use'].includes(kind);
      const { end, body } = itemEnd(code, nameAt, limit, hasBody);
      if (kind === 'impl') {
        const target = code.slice(nameAt, body === -1 ? end : body).replace(/\bwhere\b[\s\S]*$/, '').replace(/\s+/g, ' ').trim();
        const withoutGenerics = target.startsWith('<') ? target.slice(angleEnd(target)).trim() : target;
        const [first, second] = withoutGenerics.split(/ for (?!<)/);
        const typeName = (second ?? first).replace(/^&(?:'\w+ )?(?:mut )?/, '').split(/[<\s]/)[0].split('::').at(-1);
        if (second !== undefined) items.push({ kind: 'impl', name: first, owner: typeName, start: index, end, body });
        else if (body !== -1) walk(body + 1, end - 1, typeName, false);
      } else if (kind === 'mod') {
        const name = /^\w+/.exec(code.slice(nameAt))?.[0];
        if (isPublic && body !== -1 && name) walk(body + 1, end - 1, owner, false);
      } else if (kind === 'use') {
        const used = code.slice(nameAt, end - 1).replace(/\s+/g, ' ').trim();
        if (isPublic && !/^(crate|self|super)::|\*$/.test(used)) items.push({ kind, name: used, owner, start: index, end, body });
      } else if (kind !== 'macro_rules!') {
        const name = /^(?:r#)?\w+/.exec(code.slice(nameAt))?.[0];
        if (isPublic && name) items.push({ kind, name, owner, start: index, end, body });
        if (isPublic && name && kind === 'trait' && body !== -1) walk(body + 1, end - 1, name, true);
      }
      index = end;
    }
  };
  walk(0, code.length, null, false);
  return { items, code, comments };
}

function angleEnd(text) {
  let depth = 0;
  for (let index = 0; index < text.length; index += 1) {
    if (text[index] === '<') depth += 1;
    if (text[index] === '>' && text[index - 1] !== '-') depth -= 1;
    if (depth === 0) return index + 1;
  }
  return text.length;
}

/** One item's text, with no comments, attributes or empty lines, and no body for a function or a trait. */
export function definition(text, { code, comments }, item) {
  const stopsAtBody = item.kind === 'fn' || item.kind === 'trait';
  const end = stopsAtBody && item.body !== -1 ? item.body : item.end;
  let out = '';
  for (let index = item.start; index < end; index += 1) {
    if (comments[index]) continue;
    if (code[index] === '#' && /^#!?\s*\[/.test(code.slice(index, index + 4))) {
      index = closing(code, code.indexOf('[', index));
      continue;
    }
    out += text[index];
  }
  const lines = out.split('\n').map((line) => line.trimEnd()).filter((line) => line.trim() !== '');
  const indent = Math.min(...lines.slice(1).map((line) => /^ */.exec(line)[0].length), Infinity);
  const flush = lines.map((line, index) => (index === 0 || !Number.isFinite(indent) ? line : line.slice(lines.at(-1).trim() === '}' ? indent : 0)));
  const joined = flush.join('\n').trimEnd();
  const isValue = item.kind === 'const' || item.kind === 'static';
  return isValue && joined.length > LONGEST_VALUE ? `${joined.slice(0, LONGEST_VALUE)}\n... (${joined.length} characters)` : joined;
}

function sourceFiles(crate, branch) {
  const folder = `crates/${crate}/src`;
  if (branch) {
    const git = (...args) => execFileSync('git', ['-C', root, ...args], { encoding: 'utf8', maxBuffer: 64 * 1024 * 1024 });
    return git('ls-tree', '-r', '--name-only', branch, '--', `${folder}/`).split('\n').filter((file) => file.endsWith('.rs'))
      .map((file) => ({ file, text: git('show', `${branch}:${file}`) }));
  }
  const absolute = path.join(root, folder);
  if (!fs.existsSync(absolute)) return [];
  return fs.readdirSync(absolute, { recursive: true }).map((file) => String(file).split(path.sep).join('/'))
    .filter((file) => file.endsWith('.rs')).sort()
    .map((file) => ({ file: `${folder}/${file}`, text: fs.readFileSync(path.join(absolute, file), 'utf8') }));
}

const lineOf = (text, index) => text.slice(0, index).split('\n').length;

function main(argv) {
  const branch = argv[0] === '--from' ? argv[1] : null;
  const [crate, ...names] = branch ? argv.slice(2) : argv;
  if (!crate || crate.startsWith('-')) {
    console.error('usage: node scripts/port-api.mjs [--from <branch>] <crate> [<Name>...]');
    process.exit(1);
  }
  const files = sourceFiles(crate, branch).map(({ file, text }) => ({ file, text: text.replace(/\r\n/g, '\n') }))
    .map(({ file, text }) => ({ file, text, parsed: publicItems(text) }));
  if (files.length === 0) {
    console.error(`port-api: no crates/${crate}/src${branch ? ` on ${branch}` : ''}`);
    process.exit(1);
  }
  if (names.length === 0) {
    for (const { file, parsed } of files) {
      const own = parsed.items.filter(({ kind, owner }) => kind !== 'impl' && owner === null);
      if (own.length === 0) continue;
      const shown = own.map(({ kind, name }) => (kind === 'fn' ? `${name}()` : kind === 'use' ? `use ${name}` : name));
      console.log(`${file.replace(`crates/${crate}/src/`, '')}: ${shown.join(', ')}`);
    }
    console.log(`\nDefinitions: node scripts/port-api.mjs ${branch ? `--from ${branch} ` : ''}${crate} <Name>...`);
    return;
  }
  const missing = [];
  for (const wanted of names) {
    const [first, method] = wanted.replace(/\(\)$/, '').split('::');
    let found = false;
    for (const { file, text, parsed } of files) {
      const show = (item) => definition(text, parsed, item);
      const isWanted = ({ kind, name, owner }) => kind !== 'impl' && kind !== 'use'
        && (method ? owner === first && name === method : name === first);
      for (const item of parsed.items.filter(isWanted)) {
        found = true;
        console.log(`// ${file}:${lineOf(text, item.start)}${item.owner ? ` (${item.owner})` : ''}\n${show(item)}`);
      }
    }
    if (!method) {
      const members = files.flatMap(({ text, parsed }) => parsed.items.filter(({ owner, kind }) => owner === first && kind !== 'impl')
        .map((item) => `  ${definition(text, parsed, item).replace(/\s*\n\s*/g, ' ')}`));
      const traits = files.flatMap(({ parsed }) => parsed.items.filter(({ owner, kind }) => owner === first && kind === 'impl').map(({ name }) => name));
      if (members.length > 0) console.log(`// members of ${first}\n${members.join('\n')}`);
      if (traits.length > 0) console.log(`// ${first} implements ${traits.join(', ')}`);
      if (members.length > 0 || traits.length > 0) found = true;
    }
    if (found) console.log('');
    else missing.push(wanted);
  }
  if (missing.length > 0) {
    console.error(`port-api: found no public ${missing.join(', ')} in ${crate}. Without a name, the script lists what it finds. A name a macro makes up is not in it: search crates/${crate}/src.`);
    if (missing.length === names.length) process.exit(1);
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) main(process.argv.slice(2));
