// How a TypeScript original is made ready to run outside the app. scripts/port-record.mjs records with it, and
// scripts/port-speed.mjs measures with it.
import fs from 'node:fs';
import path from 'node:path';

// The names a file declares at its top level and does not export.
async function hiddenNames(file, text) {
  const { default: ts } = await import('typescript');
  const { statements } = ts.createSourceFile(file, text, ts.ScriptTarget.Latest, false);
  const has = (statement, kind) => statement.modifiers?.some((modifier) => modifier.kind === kind);
  const exported = new Set(statements.flatMap((statement) => (ts.isExportDeclaration(statement) && statement.exportClause && ts.isNamedExports(statement.exportClause) ? statement.exportClause.elements.map((element) => element.name.text) : [])));
  const names = statements.filter((statement) => !has(statement, ts.SyntaxKind.ExportKeyword) && !has(statement, ts.SyntaxKind.DeclareKeyword)).flatMap((statement) => {
    if ((ts.isFunctionDeclaration(statement) && statement.body) || ts.isClassDeclaration(statement) || ts.isEnumDeclaration(statement)) return statement.name ? [statement.name.text] : [];
    if (ts.isVariableStatement(statement)) return statement.declarationList.declarations.flatMap(({ name }) => (ts.isIdentifier(name) ? [name.text] : []));
    return [];
  });
  return [...new Set(names)].filter((name) => !exported.has(name));
}

// Lingui's texts are macros, which the app's own build compiles with the same plugin.
async function withTexts(file, text) {
  if (!/@lingui\/(react|core)\/macro/.test(text)) return text;
  const { default: babel } = await import('@babel/core');
  const syntax = file.endsWith('x') ? ['typescript', 'jsx'] : ['typescript'];
  return babel.transformSync(text, { filename: file, configFile: false, babelrc: false, parserOpts: { plugins: syntax }, plugins: ['@lingui/babel-plugin-lingui-macro'] }).code;
}

/** What esbuild gets for a file of the original: its texts compiled unless `keepsMacros`, and every top-level name exported. */
export async function originalContents(file, keepsMacros = false) {
  const text = fs.readFileSync(file, 'utf8');
  const names = (await hiddenNames(file, text)).join(', ');
  const isScript = /^\s*(module\.)?exports\b/m.test(text);
  const extra = !names ? '' : isScript ? `\nObject.assign(module.exports, { ${names} });\n` : `\nexport { ${names} };\n`;
  return { contents: keepsMacros ? text + extra : await withTexts(file, text + extra), loader: path.extname(file).slice(1).replace(/^[cm]js$/, 'js'), resolveDir: path.dirname(file) };
}

/** Whether a path, relative to the repo, is one of the original's own files. */
export const isOriginal = (name) => /^(src|packages)[\\/](?!.*node_modules)/.test(name);

/** What the originals expect of their bundler, as in the app's own build. */
export const ORIGINAL_BUILD = {
  bundle: true,
  platform: 'node',
  format: 'cjs',
  logLevel: 'error',
  define: { __KANGENTIC_DEV__: 'false', 'import.meta.env': '{}' },
  loader: { '.css': 'empty', '.wav': 'empty', '.svg': 'empty', '.png': 'empty', '.jsonl': 'text', '.txt': 'text' },
};
