// Writes the tables src/markdown_document_pipeline/ reads, from the libraries 0.74.0 pins:
//
//   node crates/renderer/utils/text/fixtures/write-tables.mjs
//
// html-properties.txt, svg-properties.txt   property-information: "property attribute kinds" a line
// slug-dropped.txt                          github-slugger: the characters a heading id leaves out
//
// The `markdown-tables` recording holds the same text, so a test fails when a table is out of date.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { droppedFromSlugs, propertyTable } from './record/markdown-tables.ts';

const folder = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../src/markdown_document_pipeline');
fs.writeFileSync(path.join(folder, 'html-properties.txt'), propertyTable('html'));
fs.writeFileSync(path.join(folder, 'svg-properties.txt'), propertyTable('svg'));
fs.writeFileSync(path.join(folder, 'slug-dropped.txt'), droppedFromSlugs());
