// Markup taken apart, as `tests/recorded/markup.rs` does it with the port's.

const ENTITIES: Record<string, string> = { '&quot;': '"', '&#x27;': "'", '&lt;': '<', '&gt;': '>', '&amp;': '&' };
const text = (written: string) => written.replace(/&(quot|#x27|lt|gt|amp);/g, (entity) => ENTITIES[entity]);

const attribute = (name: string, written: string): string => {
  const value = text(written);
  if (name === 'class') return `class=${value.split(/\s+/).filter(Boolean).join(' ')}`;
  return `${name}=${name === 'style' ? value.split(';').sort().join(';') : value}`;
};

/** A reviver that sorts the keys of an object. */
const sorted = (_key: string, value: unknown): unknown =>
  typeof value === 'object' && value !== null && !Array.isArray(value) ? Object.fromEntries(Object.entries(value).sort(([left], [right]) => (left < right ? -1 : 1))) : value;

/** The markup as a list of tags and texts. Attributes and the rules of a style are sorted. JSON that a stand-in draws is read. */
export const pieces = (html: string): unknown[] => (html.match(/<[^>]*>|[^<]+/g) ?? []).flatMap((piece) => {
  if (!piece.startsWith('<')) return [piece.startsWith('{') ? JSON.parse(text(piece), sorted) : text(piece)];
  if (/^<\/(path|rect|circle|line|polyline)>$/.test(piece)) return [];
  const name = /^<\/?[\w-]+/.exec(piece)?.[0] ?? '';
  return [[name, ...[...piece.matchAll(/([\w:-]+)="([^"]*)"/g)].map(([, key, value]) => attribute(key, value)).sort()].join(' | ')];
});
