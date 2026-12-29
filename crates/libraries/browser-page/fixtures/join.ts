/** Puts the parts of a recording into one file, in the order of the questions. */
import fs from 'node:fs';
import path from 'node:path';
import type { FullConfig } from '@playwright/test';

type Row = { place: number };

export default function join(config: FullConfig) {
  const folder = config.projects[0].outputDir;
  const parts = fs.readdirSync(folder).filter((name) => /^part-\d+\.json$/.test(name)).map((name) => JSON.parse(fs.readFileSync(path.join(folder, name), 'utf8')) as Record<string, Row[]>);
  if (parts.length !== 8) throw new Error(`${parts.length} of 8 parts are there, so the old answers stay`);
  const lines = Object.keys(parts[0]).map((kind) => {
    const rows = parts.flatMap((part) => part[kind]).sort((a, b) => a.place - b.place).map(({ place: _place, ...row }) => JSON.stringify(row));
    return `${JSON.stringify(kind)}: [\n${rows.join(',\n')}\n]`;
  });
  fs.writeFileSync(path.join(__dirname, 'answers.json'), `{\n${lines.join(',\n')}\n}\n`);
}
