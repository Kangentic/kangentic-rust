// Whether the computer is dark. The settings store asks once, while it loads, so this has to load before it.
type Listener = (event: { matches: boolean }) => void;

let hear: Listener = () => undefined;
Object.assign(globalThis, {
  matchMedia: (query: string) => ({
    matches: false,
    addEventListener: (_name: string, listener: Listener) => { if (query === '(prefers-color-scheme: dark)') hear = listener; },
    removeEventListener: () => undefined,
  }),
});

/** Turns the computer dark or light. */
export const turnDark = (matches: boolean): void => { hear({ matches }); };
