/** The table of `launch.mjs`: each start of both programs with its parts, in the middle of all runs. No file or page access. */
import { format, median } from '../port-bench/numbers.mjs';

const PARTS = [
  ['first', 'First sign'], ['whole', 'Whole'], ['outside', 'Not the app'], ['wait', 'Wait on purpose'], ['own', 'The app'], ['programs', 'Programs'], ['git', 'Git'], ['beside', 'Git beside'],
];

function cell(rows, part) {
  const values = rows.map((row) => row[part]).filter(Number.isFinite);
  if (values.length === 0) return '';
  const spread = ['whole', 'own'].includes(part) && values.length > 1 ? ` (${format(Math.min(...values))} to ${format(Math.max(...values))})` : '';
  return `${format(median(values))}${spread}`;
}

export function launchTable(results) {
  const names = [...new Set(results.flatMap(({ runs }) => runs.flatMap(({ rows }) => rows.map(({ name }) => name))))];
  const lines = [
    `| Start | Program | ${PARTS.map(([, title]) => title).join(' | ')} | Times taken |`,
    `|---|---|${PARTS.map(() => '---').join('|')}|---|`,
  ];
  for (const name of names) {
    for (const { label, runs } of results) {
      const rows = runs.flatMap((run) => run.rows.filter((row) => row.name === name));
      lines.push(`| ${name} | ${label} | ${rows.length === 0 ? PARTS.map(() => 'not measured').join(' | ') : PARTS.map(([part]) => cell(rows, part)).join(' | ')} | ${rows.length} |`);
    }
  }
  const skipped = results.flatMap(({ label, runs }) => runs.flatMap((run) => Object.entries(run.skipped).map(([part, why]) => `- ${label}, ${part}: ${why.split('\n')[0]}`)));
  const stories = results.flatMap(({ label, runs }) => {
    const told = Object.assign({}, ...[...runs].reverse().map(({ stories: those }) => those));
    return Object.entries(told).filter(([name]) => !name.includes('at once')).flatMap(([name, steps]) => ['', `${label}. ${name}, ms after the press:`, '', ...steps.map((step) => `    ${step}`)]);
  });
  return [...lines, ...(skipped.length > 0 ? ['', 'Not measured:', '', ...skipped] : []), ...stories];
}
