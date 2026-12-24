// The page in an agent's own browser, from a list. `crates/artifact-store` has recordings of the original.

type Read = { ok: true; note?: string } | { ok: false; detail: string };
interface Page { url: string; title: string; read: Read }

let page: Page | undefined;

export function showPage(shown: Page): void {
  page = shown;
}

function answer(data: object): object {
  const { read } = page!;
  if (!read.ok) return { ok: false, error: { kind: 'page-not-saved', detail: read.detail } };
  return { ok: true, data: { url: page!.url, ...data, captureNote: read.note } };
}

export async function originalFromPane(): Promise<object> {
  return answer({ name: page!.title, kind: 'web', captured: true, files: [] });
}

export async function kitFromPane(_request: object, selectors: readonly string[]): Promise<object> {
  return answer({ kit: { sheets: [], page: '', fragments: selectors.map(() => null), assets: new Map() } });
}
