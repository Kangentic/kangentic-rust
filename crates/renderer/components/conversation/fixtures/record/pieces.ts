// Markup taken apart, as `crates/renderer/components/common/tests/pieces/mod.rs` does it with the port's.

const ENTITIES: Record<string, string> = { '&quot;': '"', '&#x27;': "'", '&lt;': '<', '&gt;': '>', '&amp;': '&' };
// Half an emoji shows as U+FFFD in a page.
const plain = (text: string) => text.replace(/&(quot|#x27|lt|gt|amp);/g, (entity) => ENTITIES[entity]).toWellFormed();

const attribute = (name: string, written: string): string => {
  const value = plain(written);
  return `${name}=${name === 'class' ? value.split(/\s+/).filter(Boolean).join(' ') : value}`;
};

/** The markup as a list of tags and texts. The order of attributes and extra spaces in a class say nothing. */
export const pieces = (html: string): string[] => (html.match(/<[^>]*>|[^<]+/g) ?? []).flatMap((piece) => {
  if (!piece.startsWith('<')) return [plain(piece)];
  if (/^<\/(path|rect|circle|line|polyline|polygon|ellipse|input|img|br|col)>$/.test(piece)) return [];
  const name = /^<\/?[\w-]+/.exec(piece)?.[0] ?? '';
  return [[name, ...[...piece.matchAll(/([\w:-]+)="([^"]*)"/g)].map(([, key, value]) => attribute(key, value)).sort()].join(' | ')];
});
