// Records `left.localeCompare(right)` as Electron answers it, for `js::locale_compare`.
//
//   node crates/shared-domain/fixtures/record-electron.mjs
//
// scripts/port-record.mjs runs in Node, whose Intl does not always answer like Electron's. So this starts
// itself again inside Electron, as plain Node with no window. port-check does not run it: the answers
// change only with another Electron.
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import { fileURLToPath } from 'node:url';

if (!process.versions.electron) {
  const { default: electron } = await import('electron');
  const { status } = spawnSync(electron, [fileURLToPath(import.meta.url)], {
    stdio: 'inherit',
    env: { ...process.env, ELECTRON_RUN_AS_NODE: '1' },
  });
  process.exit(status ?? 1);
}

const words = [
  '', ' ', 'a', 'A', 'b', 'B', 'aa', 'ab', 'a b', 'a-b', 'a_b', 'a.b', 'a/b', 'a:b', 'a[b', 'a1', 'a10', 'a2', 'á', 'à', 'Á', 'ä', 'æ', 'ae', 'z', 'ß', 'ss', 'é', 'e\u0301', 'e', 'f',
  'claude-opus-4-8', 'claude-opus-4-8[1m]', 'claude-opus-4-8-20260301', 'claude-opus-4-10', 'claude-opus-4', 'Claude-Opus-4', 'gpt-5.5', 'gpt-5', 'gpt-5-mini', 'o3',
  '1', '10', '2', '٤', '-', '_', '.', '$', '~', '🚀', '🚁', '日本', '中文', '가', 'я', 'Я', 'ё', 'ñ', 'n', 'o', 'ø', 'İ', 'i', 'I', 'ı', '\u0000', 'a\u0000', '\u200D', '\uFEFF', '\uFFFD', 'co-op', 'coop', 'CO-OP',
];
const rows = words.map((left) => `    ${JSON.stringify({ input: [left, words], output: words.map((right) => Math.sign(left.localeCompare(right, 'en-US'))) })}`);
fs.writeFileSync(
  new URL('locale-compare.json', import.meta.url),
  `{\n  "sources": ["String.prototype.localeCompare"],\n  "cases": [\n${rows.join(',\n')}\n  ]\n}\n`,
);
console.log(`locale-compare: ${words.length ** 2} pairs, Electron ${process.versions.electron}, ICU ${process.versions.icu}`);
