/**
 * For the recorder of another crate that gathers entries from here. Import it before them: `page.ts` puts its own
 * `window` in the place of the one that recorder has, and `onPage` puts a document there. All else it records
 * has to find its own again.
 */
const NAMES = [
  'window', 'electronAPI', 'location', 'document', 'Node', 'Element', 'HTMLElement', 'HTMLInputElement', 'HTMLTextAreaElement', 'KeyboardEvent',
  'innerWidth', 'innerHeight', 'getSelection', 'CSS', 'getComputedStyle', 'requestAnimationFrame',
];
const globalsNow = () => NAMES.map((name) => [name, Object.getOwnPropertyDescriptor(globalThis, name)] as const);
const put = (globals: ReturnType<typeof globalsNow>): void => {
  for (const [name, known] of globals) {
    if (known) Object.defineProperty(globalThis, name, known);
    else delete (globalThis as unknown as Record<string, unknown>)[name];
  }
};
const outside = globalsNow();

type Entry = { call: (...values: never[]) => unknown };

/** The same entries. Each call finds the page of this folder, and leaves the one of the other recorder behind. Call it once. */
export function onItsOwnPage<Entries extends Record<string, Entry>>(entries: Entries): Entries {
  const own = globalsNow();
  put(outside);
  return Object.fromEntries(Object.entries(entries).map(([name, entry]) => [name, {
    ...entry,
    call: async (...values: never[]) => {
      const before = globalsNow();
      put(own);
      try {
        return await entry.call(...values);
      } finally {
        put(before);
      }
    },
  }])) as Entries;
}
