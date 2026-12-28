const ENTITIES: Record<string, string> = { '&quot;': '"', '&#x27;': "'", '&lt;': '<', '&gt;': '>', '&amp;': '&' };
const plain = (text: string) => text.replace(/&(quot|#x27|lt|gt|amp);/g, (entity) => ENTITIES[entity]);

/**
 * The markup as a list of tags and texts. The order and the case of attributes and extra spaces in a class say nothing.
 * In a browser React writes no `autofocus`. It gives the element the focus itself. And only as text does it ask for a
 * picture early, with a `link` before everything else. A recording has no address for a picture of the mascot.
 */
export const pieces = (html: string): string[] => (html.replace(/<!--.*?-->|<link rel="preload"[^>]*>/g, '').match(/<[^>]*>|[^<]+/g) ?? []).flatMap((piece) => {
  if (!piece.startsWith('<')) return [plain(piece)];
  if (/^<\/(path|rect|circle|line|polyline|polygon|ellipse|input|img|br|col)>$/.test(piece)) return [];
  const name = /^<\/?[\w-]+/.exec(piece)?.[0] ?? '';
  const attributes = [...piece.matchAll(/([\w:-]+)="([^"]*)"/g)]
    .filter(([, key]) => key.toLowerCase() !== 'autofocus' && !(key === 'src' && piece.includes('overseer-frame')))
    .map(([, key, value]) => `${key.toLowerCase()}=${key === 'class' ? plain(value).split(/\s+/).filter(Boolean).join(' ') : plain(value)}`)
    .sort();
  return [[name, ...attributes].join(' | ')];
});
