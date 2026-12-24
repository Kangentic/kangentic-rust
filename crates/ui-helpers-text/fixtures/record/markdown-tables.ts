// The tables of property-information and github-slugger as text. ../write-tables.mjs writes them to src/.
import { html, svg } from 'property-information';
import { slug } from 'github-slugger';

const KINDS = [
  ['b', 'boolean'],
  ['o', 'overloadedBoolean'],
  ['n', 'number'],
  ['s', 'spaceSeparated'],
  ['c', 'commaSeparated'],
  ['m', 'commaOrSpaceSeparated'],
] as const;

export function propertyTable(space: 'html' | 'svg'): string {
  const schema = space === 'html' ? html : svg;
  const lines: string[] = [];
  const looked: Record<string, string> = {};
  for (const [property, info] of Object.entries(schema.property)) {
    const kinds = KINDS.filter(([, kind]) => info[kind]).map(([letter]) => letter).join('');
    lines.push(`${property} ${info.attribute} ${kinds || '-'}`);
    looked[property.toLowerCase()] = property;
    looked[info.attribute.toLowerCase()] = property;
  }
  // The port looks a name up by its lowercase property or attribute, the later line winning.
  for (const [name, property] of Object.entries(schema.normal)) {
    if (looked[name] !== property) throw new Error(`${space}: ${name} finds ${looked[name]}, not ${property}`);
  }
  if (Object.keys(looked).length !== Object.keys(schema.normal).length) throw new Error(`${space}: a name too many`);
  return `${lines.join('\n')}\n`;
}

/** Hexadecimal ranges, one a line, of every character github-slugger removes. */
export function droppedFromSlugs(): string {
  const lines: string[] = [];
  let start = -1;
  for (let code = 0; code <= 0x110000; code++) {
    const character = code < 0x110000 && !(code >= 0xd800 && code <= 0xdfff) ? String.fromCodePoint(code) : null;
    const dropped = character !== null && slug(character, true) === '';
    if (dropped && start < 0) start = code;
    if (!dropped && start >= 0) {
      lines.push(`${start.toString(16)} ${(code - 1).toString(16)}`);
      start = -1;
    }
  }
  return `${lines.join('\n')}\n`;
}
