// Markup in a form that two drawings can be compared in.
const ENTITIES: Record<string, string> = { '&quot;': '"', '&#x27;': "'", '&lt;': '<', '&gt;': '>', '&amp;': '&' };
const plain = (text: string) => text.replace(/&(quot|#x27|lt|gt|amp);/g, (entity) => ENTITIES[entity]);

/**
 * The markup as a list of tags and texts. The order of attributes and extra spaces in a class say nothing. When React draws to
 * text, it puts a preload `link` for each picture before everything else. A page never has it, so it is left out.
 */
export const pieces = (html: string): string[] => (html.replace(/<link rel="preload"[^>]*>/g, '').match(/<[^>]*>|[^<]+/g) ?? []).flatMap((piece) => {
  if (!piece.startsWith('<')) return [plain(piece)];
  if (/^<\/(path|rect|circle|line|polyline|polygon|ellipse|input|img|br|col)>$/.test(piece)) return [];
  const name = /^<\/?[\w-]+/.exec(piece)?.[0] ?? '';
  const attributes = [...piece.matchAll(/([\w:-]+)="([^"]*)"/g)]
    .map(([, key, value]) => `${key}=${key === 'class' ? plain(value).split(/\s+/).filter(Boolean).join(' ') : plain(value)}`)
    .sort();
  return [[name, ...attributes].join(' | ')];
});
